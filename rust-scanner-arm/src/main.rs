// rust-scanner-arm — bản CPU tối ưu cho ARM/Termux.
// Lõi field/ec giữ nguyên bản đã validate. Khác bản CPU gốc ở 4 điểm:
//   1) tra target bằng mảng sort theo 8 byte đầu (đọc thẳng limb cao) thay HashMap+SipHash
//   2) GLV ×3: mỗi điểm phủ {k, λk, λ²k} (thêm nhánh β²)
//   3) cửa sổ batch chỉnh được (--window, mặc định 1024) -> ít lần nghịch đảo
//   4) build: target-cpu=native + LTO (xem .cargo/config.toml, Cargo.toml)
//
// Logic quét: N thread interleave, thread i bắt đầu base+offset+i, bước nhảy = N;
// cửa sổ W điểm -> Montgomery batch inversion -> tra Set. Trúng -> verify -> found.json.
//
// Dùng: rust-scanner-arm --targets <file.json> [--cores N] [--window W] [--base <hex>]
//                        [--reset] [--no-state] [--state f.json] [--out found.json] [--selftest]
mod ec;
mod field;
mod sha256;

use ec::{scalar_mul_g, LAMBDA, U256};
use field::{Fe, BETA};
use sha256::sha256;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

// Tập mục tiêu: sort theo 8 byte đầu của X (= limb cao n[3], big-endian numeric).
// Tra bằng binary search trên u64 rồi xác nhận đủ 32 byte -> không băm, không SipHash.
struct TargetSet {
    pref: Vec<u64>,        // n[3] của từng X, đã sort tăng dần
    full: Vec<[u8; 32]>,   // X đầy đủ (big-endian), cùng thứ tự
    idx: Vec<usize>,       // chỉ số gốc trong danh sách ví
}
impl TargetSet {
    fn build(xb: &[[u8; 32]]) -> Self {
        let mut v: Vec<(u64, [u8; 32], usize)> = xb
            .iter()
            .enumerate()
            .map(|(i, b)| (Fe::from_bytes_be(b).n[3], *b, i))
            .collect();
        v.sort_by_key(|t| t.0);
        TargetSet {
            pref: v.iter().map(|t| t.0).collect(),
            full: v.iter().map(|t| t.1).collect(),
            idx: v.iter().map(|t| t.2).collect(),
        }
    }
    // hi = fe.n[3] (truyền sẵn để khỏi tính lại); chỉ to_bytes_be khi prefix trùng.
    #[inline(always)]
    fn get(&self, hi: u64, fe: &Fe) -> Option<usize> {
        let mut lo = self.pref.partition_point(|&q| q < hi);
        if lo >= self.pref.len() || self.pref[lo] != hi {
            return None;
        }
        let xb = fe.to_bytes_be();
        while lo < self.pref.len() && self.pref[lo] == hi {
            if self.full[lo] == xb {
                return Some(self.idx[lo]);
            }
            lo += 1;
        }
        None
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let flag = |name: &str| args.iter().any(|a| a == name);
    let opt = |name: &str| -> Option<String> {
        args.iter().position(|a| a == name).and_then(|i| args.get(i + 1).cloned())
    };

    if flag("--selftest") {
        selftest();
        return;
    }

    let targets_path = match opt("--targets") {
        Some(p) => p,
        None => {
            eprintln!("Thiếu --targets <file.json>");
            std::process::exit(1);
        }
    };
    let state_path = opt("--state").unwrap_or_else(|| "sat-state.json".into());
    let out_path = opt("--out").unwrap_or_else(|| "found.json".into());
    let no_state = flag("--no-state");
    let reset = flag("--reset");
    let window: usize = opt("--window").and_then(|s| s.parse().ok()).unwrap_or(1024).max(1);
    let cores: usize = opt("--cores")
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| std::thread::available_parallelism().map(|n| n.get()).unwrap_or(1))
        .max(1);

    // ----- nạp mục tiêu -----
    let raw = std::fs::read_to_string(&targets_path).unwrap_or_else(|e| {
        eprintln!("không đọc được targets: {e}");
        std::process::exit(1);
    });
    let (xs_hex, addrs) = parse_targets(&raw);
    if xs_hex.is_empty() {
        eprintln!("targets cần .wallets[] hoặc .xs[]");
        std::process::exit(1);
    }
    let mut xbytes: Vec<[u8; 32]> = Vec::with_capacity(xs_hex.len());
    for (i, h) in xs_hex.iter().enumerate() {
        match hex32(h) {
            Some(b) => xbytes.push(b),
            None => {
                eprintln!("toạ độ X #{i} không hợp lệ: {h}");
                std::process::exit(1);
            }
        }
    }
    let ts = Arc::new(TargetSet::build(&xbytes));

    // ----- seed/offset (resume như localStorage) -----
    let (seed, offset0) = if no_state {
        (rand_seed(), 0u64)
    } else if !reset {
        match read_state(&state_path) {
            Some((s, o)) => (s, o),
            None => (rand_seed(), 0),
        }
    } else {
        (rand_seed(), 0)
    };
    let (base, base_label) = if let Some(h) = opt("--base") {
        let b = hex32(&h).unwrap_or_else(|| {
            eprintln!("--base hex không hợp lệ");
            std::process::exit(1);
        });
        (U256::from_bytes_be(&b), "(base override)".to_string())
    } else {
        (U256::from_bytes_be(&sha256(seed.as_bytes())), format!("seed {seed}"))
    };

    println!("Mục tiêu : {} ví | cores: {} | window: {} | stride: {}", xs_hex.len(), cores, window, cores);
    println!("base     : {} ({})", base.to_hex(), base_label);
    if no_state {
        println!("offset   : {} (không lưu state)", offset0);
    } else {
        println!("offset   : {} (resume từ {})", offset0, state_path);
    }
    println!("Dò tới khi khớp một ví thì dừng (Ctrl+C để dừng — state lưu mỗi giây)...\n");

    // ----- dò song song -----
    let stop = Arc::new(AtomicBool::new(false));
    let tried = Arc::new(AtomicU64::new(0));
    let found: Arc<Mutex<Option<(U256, usize)>>> = Arc::new(Mutex::new(None));
    let stride = cores as u64;

    let mut handles = Vec::new();
    for i in 0..cores {
        let start_k = base.add_u64(offset0 + i as u64);
        let ts = Arc::clone(&ts);
        let stop = Arc::clone(&stop);
        let tried = Arc::clone(&tried);
        let found = Arc::clone(&found);
        handles.push(std::thread::spawn(move || {
            worker(start_k, stride, window, &ts, &stop, &tried, &found);
        }));
    }

    // ----- in tốc độ + lưu state mỗi giây -----
    let start_t = Instant::now();
    let mut last_t = Instant::now();
    let mut last_o = offset0;
    let save = |o: u64| {
        if !no_state {
            let _ = std::fs::write(&state_path, format!("{{\"seed\":\"{seed}\",\"offset\":{o}}}"));
        }
    };
    loop {
        std::thread::sleep(Duration::from_millis(1000));
        let o = offset0 + tried.load(Ordering::Relaxed);
        let dt = last_t.elapsed().as_secs_f64();
        let rate = if dt > 0.0 { (o - last_o) as f64 / dt } else { 0.0 };
        last_t = Instant::now();
        last_o = o;
        print!("\rĐã dò {} key, {} key/s, {} worker   ", grp(o), grp(rate as u64), cores);
        use std::io::Write;
        let _ = std::io::stdout().flush();
        save(o);
        if stop.load(Ordering::Relaxed) {
            break;
        }
    }
    for h in handles {
        let _ = h.join();
    }
    let _ = start_t;

    // ----- kết quả -----
    let guard = found.lock().unwrap();
    let (fk, idx) = match *guard {
        Some(v) => v,
        None => {
            println!("\nDừng, chưa khớp ví nào.");
            return;
        }
    };
    let got = scalar_mul_g(&fk).affine().0.to_bytes_be();
    let verified = got == xbytes[idx];
    let addr = addrs.get(idx).cloned().unwrap_or_default();
    let key_hex = fk.to_hex();
    let x_hex = xs_hex[idx].clone();
    let rec = format!(
        "{{\n  \"key\": \"{key_hex}\",\n  \"x\": \"{x_hex}\",\n  \"address\": \"{addr}\",\n  \"verified\": {verified}\n}}\n"
    );
    let _ = std::fs::write(&out_path, &rec);
    save(offset0 + tried.load(Ordering::Relaxed));
    println!("\n=== TRÚNG ===");
    println!("  ví         : {}", if addr.is_empty() { "(không rõ địa chỉ)".into() } else { addr });
    println!("  private key: {key_hex}");
    println!("  verify     : {}", if verified { "KHỚP" } else { "KHÔNG khớp (lỗi logic)" });
    println!("  đã lưu     : {out_path}");
}

fn worker(
    start_k: U256,
    stride: u64,
    window: usize,
    ts: &TargetSet,
    stop: &AtomicBool,
    tried: &AtomicU64,
    found: &Mutex<Option<(U256, usize)>>,
) {
    let (sx, sy) = scalar_mul_g(&U256::from_u64(stride)).affine(); // bước nhảy = stride*G
    let beta = Fe { n: BETA };
    let lam = U256(LAMBDA);
    let mut cur = scalar_mul_g(&start_k);

    let mut xbuf = vec![Fe::zero(); window];
    let mut zbuf = vec![Fe::zero(); window];
    let mut zero = vec![false; window];
    let mut prefix = vec![Fe::zero(); window + 1];

    let mut key = start_k;
    while !stop.load(Ordering::Relaxed) {
        let batch_start = key;
        for i in 0..window {
            xbuf[i] = cur.x;
            if cur.z.is_zero() {
                zbuf[i] = Fe::one();
                zero[i] = true;
            } else {
                zbuf[i] = cur.z;
                zero[i] = false;
            }
            cur = cur.add_affine(&sx, &sy);
        }
        key = batch_start.add_u64((window as u64) * stride);

        prefix[0] = Fe::one();
        for i in 0..window {
            prefix[i + 1] = prefix[i].mul(&zbuf[i]);
        }
        let mut ia = prefix[window].inv();
        for i in (0..window).rev() {
            let zinv = ia.mul(&prefix[i]);
            ia = ia.mul(&zbuf[i]);
            if zero[i] {
                continue;
            }
            let z2 = zinv.sqr();
            let ax = xbuf[i].mul(&z2);
            let k = batch_start.add_u64((i as u64) * stride);
            // (1) x trực tiếp -> khoá k
            if let Some(idx) = ts.get(ax.n[3], &ax) {
                report(found, stop, k, idx);
                return;
            }
            // (2) β·x -> khoá λ·k
            let bx = beta.mul(&ax);
            if let Some(idx) = ts.get(bx.n[3], &bx) {
                let kr = if k.ge_n() { k.sub_n() } else { k };
                report(found, stop, lam.mulmod_n(&kr), idx);
                return;
            }
            // (3) β²·x -> khoá λ²·k
            let b2x = beta.mul(&bx);
            if let Some(idx) = ts.get(b2x.n[3], &b2x) {
                let kr = if k.ge_n() { k.sub_n() } else { k };
                let lk = lam.mulmod_n(&kr);
                report(found, stop, lam.mulmod_n(&lk), idx);
                return;
            }
        }
        // mỗi điểm phủ 3 khoá nhờ GLV (k, λk, λ²k)
        tried.fetch_add((3 * window) as u64, Ordering::Relaxed);
    }
}

fn report(found: &Mutex<Option<(U256, usize)>>, stop: &AtomicBool, key: U256, idx: usize) {
    let mut g = found.lock().unwrap();
    if g.is_none() {
        *g = Some((key, idx));
    }
    stop.store(true, Ordering::Relaxed);
}

fn selftest() {
    let vecs = [
        (1u64, "79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798"),
        (2, "c6047f9441ed7d6d3045406e95c07cd85c778e4b8cef3ca7abac09b95c709ee5"),
        (3, "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9"),
        (5, "2f8bde4d1a07209355b4a7250a5c5128e88b84bddc619ab7cba8d569b240efe4"),
    ];
    let mut ok = true;
    for (k, exp) in vecs {
        let got = hex::encode(&scalar_mul_g(&U256::from_u64(k)).affine().0.to_bytes_be());
        let pass = got == exp;
        ok &= pass;
        println!("{k}G x: {}", if pass { "OK".into() } else { format!("FAIL\n  got {got}\n  exp {exp}") });
    }
    // GLV ×3: β·x = x(λk), β²·x = x(λ²k)
    let beta = Fe { n: BETA };
    let lam = U256(LAMBDA);
    let mut glv_ok = true;
    for k in [1u64, 2, 3, 7, 123456789] {
        let ku = U256::from_u64(k);
        let x = scalar_mul_g(&ku).affine().0;
        let bx = beta.mul(&x);
        let b2x = beta.mul(&bx);
        let lk = ku.mulmod_n(&lam);
        let l2k = lk.mulmod_n(&lam);
        if scalar_mul_g(&lk).affine().0 != bx || scalar_mul_g(&l2k).affine().0 != b2x {
            glv_ok = false;
        }
    }
    println!("GLV β/β²: {}", if glv_ok { "OK" } else { "FAIL" });
    ok &= glv_ok;

    // TargetSet: build + tra lại chính nó
    let mut xb: Vec<[u8; 32]> = Vec::new();
    for k in [1u64, 7, 99, 123456789] {
        xb.push(scalar_mul_g(&U256::from_u64(k)).affine().0.to_bytes_be());
    }
    let ts = TargetSet::build(&xb);
    let mut set_ok = true;
    for k in [1u64, 7, 99, 123456789] {
        let fe = scalar_mul_g(&U256::from_u64(k)).affine().0;
        match ts.get(fe.n[3], &fe) {
            Some(i) if xb[i] == fe.to_bytes_be() => {}
            _ => set_ok = false,
        }
    }
    // miss: điểm 2G không có trong set -> phải trả None
    let miss = scalar_mul_g(&U256::from_u64(2)).affine().0;
    if ts.get(miss.n[3], &miss).is_some() {
        set_ok = false;
    }
    println!("TargetSet: {}", if set_ok { "OK" } else { "FAIL" });
    ok &= set_ok;

    if ok {
        println!("=> field, point, GLV ×3 & TargetSet ĐÚNG");
    } else {
        println!("=> SAI — còn bug");
        std::process::exit(1);
    }
}

// ---------- tiện ích ----------
mod hex {
    pub fn encode(b: &[u8]) -> String {
        let mut s = String::with_capacity(b.len() * 2);
        for x in b {
            s.push_str(&format!("{x:02x}"));
        }
        s
    }
}

fn hex32(h: &str) -> Option<[u8; 32]> {
    let h = h.trim().trim_start_matches("0x").trim_start_matches("0X");
    let h = format!("{:0>64}", h);
    if h.len() != 64 {
        return None;
    }
    let mut b = [0u8; 32];
    for i in 0..32 {
        b[i] = u8::from_str_radix(&h[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(b)
}

fn rand_seed() -> String {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
    let pid = std::process::id();
    let stack = &nanos as *const _ as usize;
    let h = sha256(format!("{nanos}-{pid}-{stack}").as_bytes());
    hex::encode(&h[..16])
}

fn read_state(path: &str) -> Option<(String, u64)> {
    let s = std::fs::read_to_string(path).ok()?;
    let seed = values_for_key(&s, "seed").into_iter().next()?;
    let off = num_for_key(&s, "offset").unwrap_or(0);
    if seed.is_empty() { None } else { Some((seed, off)) }
}

fn parse_targets(s: &str) -> (Vec<String>, Vec<String>) {
    if s.contains("\"wallets\"") {
        (values_for_key(s, "x"), values_for_key(s, "address"))
    } else {
        (array_for_key(s, "xs"), array_for_key(s, "addrs"))
    }
}

fn is_ws(b: u8) -> bool { b == b' ' || b == b'\n' || b == b'\r' || b == b'\t' }
fn read_str(b: &[u8], mut i: usize) -> Option<(String, usize)> {
    while i < b.len() && is_ws(b[i]) { i += 1; }
    if i >= b.len() || b[i] != b'"' { return None; }
    i += 1;
    let start = i;
    while i < b.len() && b[i] != b'"' { i += 1; }
    Some((String::from_utf8_lossy(&b[start..i]).to_string(), i + 1))
}
fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() { return None; }
    (from..=hay.len() - needle.len()).find(|&i| &hay[i..i + needle.len()] == needle)
}
fn values_for_key(s: &str, key: &str) -> Vec<String> {
    let b = s.as_bytes();
    let pat = format!("\"{key}\"");
    let pb = pat.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(p) = find(b, pb, i) {
        let mut j = p + pb.len();
        while j < b.len() && is_ws(b[j]) { j += 1; }
        if j < b.len() && b[j] == b':' {
            j += 1;
            if let Some((v, e)) = read_str(b, j) { out.push(v); i = e; continue; }
        }
        i = p + pb.len();
    }
    out
}
fn array_for_key(s: &str, key: &str) -> Vec<String> {
    let b = s.as_bytes();
    let pat = format!("\"{key}\"");
    let mut out = Vec::new();
    if let Some(p) = find(b, pat.as_bytes(), 0) {
        let mut j = p + pat.len();
        while j < b.len() && b[j] != b'[' { j += 1; }
        j += 1;
        loop {
            while j < b.len() && (is_ws(b[j]) || b[j] == b',') { j += 1; }
            if j >= b.len() || b[j] == b']' { break; }
            if b[j] == b'"' {
                if let Some((v, e)) = read_str(b, j) { out.push(v); j = e; continue; }
            }
            break;
        }
    }
    out
}
fn num_for_key(s: &str, key: &str) -> Option<u64> {
    let b = s.as_bytes();
    let pat = format!("\"{key}\"");
    let p = find(b, pat.as_bytes(), 0)?;
    let mut j = p + pat.len();
    while j < b.len() && (is_ws(b[j]) || b[j] == b':') { j += 1; }
    let start = j;
    while j < b.len() && b[j].is_ascii_digit() { j += 1; }
    s[start..j].parse().ok()
}

fn grp(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::new();
    for (i, c) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 { out.push('.'); }
        out.push(*c as char);
    }
    out
}
