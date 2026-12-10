// rust-scanner — port bản Bun CLI sang Rust, field 4×u64 viết tay (không crate ngoài).
// GIỮ NGUYÊN logic: base = SHA256(seed); N thread, thread i bắt đầu base+offset+i,
// bước nhảy = N (interleave); cửa sổ 256 điểm -> Montgomery batch inversion -> tra Set;
// offset lũy tiến (resume). Trúng -> kiểm chứng -> ghi found.json.
//
// Dùng: rust-scanner --targets <file.json> [--cores N] [--reset] [--no-state]
//                    [--state sat-state.json] [--out found.json] [--selftest]
mod ec;
mod field;
mod gpu;
mod kernel;
mod sha256;

use ec::{scalar_mul_g, LAMBDA, U256};
use field::{Fe, BETA};
use gpu::Gpu;
use sha256::sha256;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const W: usize = 256; // số điểm mỗi cửa sổ (đường CPU)
const GPU_THREADS: i32 = 1 << 18; // 262144
const GPU_STEPS: u64 = 2048;

// Khởi tạo GPU an toàn: cudarc (dynamic-loading) PANIC nếu thiếu libcuda, nên bọc
// catch_unwind để báo gọn thay vì crash khi máy không có GPU.
fn gpu_init(limbs: &[u64]) -> Result<Gpu, String> {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let r = std::panic::catch_unwind(|| Gpu::new(limbs));
    std::panic::set_hook(prev);
    match r {
        Ok(Ok(g)) => Ok(g),
        Ok(Err(e)) => Err(e.to_string()),
        Err(_) => Err("không nạp được CUDA (thiếu GPU/driver/libcuda)".into()),
    }
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let flag = |name: &str| args.iter().any(|a| a == name);
    let opt = |name: &str| -> Option<String> {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1).cloned())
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
    let cores: usize = opt("--cores")
        .and_then(|s| s.parse().ok())
        .unwrap_or_else(|| {
            std::thread::available_parallelism()
                .map(|n| n.get())
                .unwrap_or(1)
        })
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
    let mut tmap: HashMap<[u8; 32], usize> = HashMap::with_capacity(xs_hex.len());
    let mut xbytes: Vec<[u8; 32]> = Vec::with_capacity(xs_hex.len());
    for (i, h) in xs_hex.iter().enumerate() {
        let b = match hex32(h) {
            Some(b) => b,
            None => {
                eprintln!("toạ độ X #{i} không hợp lệ: {h}");
                std::process::exit(1);
            }
        };
        tmap.insert(b, i);
        xbytes.push(b);
    }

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
    // --base <hex> ép điểm xuất phát trực tiếp (bỏ qua seed); tiện test / quét dải cụ thể.
    let (base, base_label) = if let Some(h) = opt("--base") {
        let b = hex32(&h).unwrap_or_else(|| {
            eprintln!("--base hex không hợp lệ");
            std::process::exit(1);
        });
        (U256::from_bytes_be(&b), "(base override)".to_string())
    } else {
        (
            U256::from_bytes_be(&sha256(seed.as_bytes())),
            format!("seed {seed}"),
        )
    };

    println!(
        "Mục tiêu : {} ví | cores: {} | stride: {}",
        xs_hex.len(),
        cores,
        cores
    );
    println!("base     : {} ({})", base.to_hex(), base_label);
    if no_state {
        println!("offset   : {} (không lưu state)", offset0);
    } else {
        println!("offset   : {} (resume từ {})", offset0, state_path);
    }
    println!("Dò tới khi khớp một ví thì dừng (Ctrl+C để dừng — state lưu mỗi giây)...\n");

    // ===== GPU (mặc định); --cpu để ép chạy trên CPU =====
    if !flag("--cpu") {
        let n = xbytes.len();
        let mut order: Vec<usize> = (0..n).collect();
        order.sort_by(|&a, &b| xbytes[a].cmp(&xbytes[b])); // BE bytes lexicographic = numeric
        let mut sorted_limbs: Vec<u64> = Vec::with_capacity(n * 4);
        for &idx in &order {
            sorted_limbs.extend_from_slice(&Fe::from_bytes_be(&xbytes[idx]).n);
        }
        let g = match gpu_init(&sorted_limbs) {
            Ok(g) => g,
            Err(e) => {
                eprintln!("Không khởi tạo GPU được: {e}");
                eprintln!("(cần GPU NVIDIA + driver + nvrtc; hoặc chạy CPU bằng --cpu)");
                std::process::exit(1);
            }
        };
        println!("GPU: {} thread x {} bước/wave\n", GPU_THREADS, GPU_STEPS);

        let mut last_t = std::time::Instant::now();
        let mut tried: u64 = offset0;
        let mut last_o = offset0;
        let mut base_g = base;
        loop {
            match g.scan(base_g.0, GPU_THREADS, GPU_STEPS) {
                Ok(Some((keyl, pos))) => {
                    let key = U256(keyl);
                    let idx = order[pos];
                    let verified = scalar_mul_g(&key).affine().0.to_bytes_be() == xbytes[idx];
                    let addr = addrs.get(idx).cloned().unwrap_or_default();
                    let rec = format!(
                        "{{\n  \"key\": \"{}\",\n  \"x\": \"{}\",\n  \"address\": \"{}\",\n  \"verified\": {}\n}}\n",
                        key.to_hex(), xs_hex[idx], addr, verified);
                    let _ = std::fs::write(&out_path, &rec);
                    if !no_state {
                        let _ = std::fs::write(
                            &state_path,
                            format!("{{\"seed\":\"{seed}\",\"offset\":{tried}}}"),
                        );
                    }
                    println!("\n=== TRÚNG ===");
                    println!(
                        "  ví         : {}",
                        if addr.is_empty() {
                            "(không rõ địa chỉ)".into()
                        } else {
                            addr
                        }
                    );
                    println!("  private key: {}", key.to_hex());
                    println!(
                        "  verify     : {}",
                        if verified {
                            "KHỚP"
                        } else {
                            "KHÔNG khớp (lỗi logic)"
                        }
                    );
                    println!("  đã lưu     : {out_path}");
                    return;
                }
                Ok(None) => {}
                Err(e) => {
                    eprintln!("\nLỗi GPU: {e}");
                    std::process::exit(1);
                }
            }
            tried += (GPU_THREADS as u64) * GPU_STEPS * 3; // ×3 nhờ GLV (x, βx, β²x)
            base_g = base_g.add_u64((GPU_THREADS as u64) * GPU_STEPS);
            let dt = last_t.elapsed().as_secs_f64();
            if dt >= 1.0 {
                let rate = (tried - last_o) as f64 / dt;
                last_t = std::time::Instant::now();
                last_o = tried;
                print!(
                    "\rĐã dò {} key, {} key/s, GPU {} thread   ",
                    grp(tried),
                    grp(rate as u64),
                    GPU_THREADS
                );
                use std::io::Write;
                let _ = std::io::stdout().flush();
                if !no_state {
                    let _ = std::fs::write(
                        &state_path,
                        format!("{{\"seed\":\"{seed}\",\"offset\":{tried}}}"),
                    );
                }
            }
        }
    }

    // ===== CPU (--cpu) =====
    let tmap = Arc::new(tmap);
    let stop = Arc::new(AtomicBool::new(false));
    let tried = Arc::new(AtomicU64::new(0));
    let found: Arc<Mutex<Option<(U256, usize)>>> = Arc::new(Mutex::new(None));
    let stride = cores as u64;

    let mut handles = Vec::new();
    for i in 0..cores {
        let start_k = base.add_u64(offset0 + i as u64);
        let tmap = Arc::clone(&tmap);
        let stop = Arc::clone(&stop);
        let tried = Arc::clone(&tried);
        let found = Arc::clone(&found);
        handles.push(std::thread::spawn(move || {
            worker(start_k, stride, &tmap, &stop, &tried, &found);
        }));
    }

    // ----- in tốc độ + lưu state mỗi giây -----
    let start_t = Instant::now();
    let mut last_t = Instant::now();
    let mut last_o = offset0;
    let save = |o: u64| {
        if !no_state {
            let _ = std::fs::write(
                &state_path,
                format!("{{\"seed\":\"{seed}\",\"offset\":{o}}}"),
            );
        }
    };
    loop {
        std::thread::sleep(Duration::from_millis(1000));
        let o = offset0 + tried.load(Ordering::Relaxed);
        let dt = last_t.elapsed().as_secs_f64();
        let rate = if dt > 0.0 {
            (o - last_o) as f64 / dt
        } else {
            0.0
        };
        last_t = Instant::now();
        last_o = o;
        print!(
            "\rĐã dò {} key, {} key/s, {} worker   ",
            grp(o),
            grp(rate as u64),
            cores
        );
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
    println!(
        "  ví         : {}",
        if addr.is_empty() {
            "(không rõ địa chỉ)".into()
        } else {
            addr
        }
    );
    println!("  private key: {key_hex}");
    println!(
        "  verify     : {}",
        if verified {
            "KHỚP"
        } else {
            "KHÔNG khớp (lỗi logic)"
        }
    );
    println!("  đã lưu     : {out_path}");
}

fn worker(
    start_k: U256,
    stride: u64,
    tmap: &HashMap<[u8; 32], usize>,
    stop: &AtomicBool,
    tried: &AtomicU64,
    found: &Mutex<Option<(U256, usize)>>,
) {
    let (sx, sy) = scalar_mul_g(&U256::from_u64(stride)).affine(); // bước nhảy = stride*G
    let beta = Fe { n: BETA };
    let lam = U256(LAMBDA);
    let mut cur = scalar_mul_g(&start_k);

    let mut xbuf = [Fe::zero(); W];
    let mut zbuf = [Fe::zero(); W];
    let mut zero = [false; W];
    let mut prefix = [Fe::zero(); W + 1];

    let mut key = start_k;
    while !stop.load(Ordering::Relaxed) {
        let batch_start = key;
        for i in 0..W {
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
        key = batch_start.add_u64((W as u64) * stride);

        prefix[0] = Fe::one();
        for i in 0..W {
            prefix[i + 1] = prefix[i].mul(&zbuf[i]);
        }
        let mut ia = prefix[W].inv();
        for i in (0..W).rev() {
            let zinv = ia.mul(&prefix[i]);
            ia = ia.mul(&zbuf[i]);
            if zero[i] {
                continue;
            }
            let z2 = zinv.sqr();
            let ax = xbuf[i].mul(&z2);
            // khoá ứng với điểm này
            let k = batch_start.add_u64((i as u64) * stride);
            // (1) so trực tiếp x
            if let Some(&idx) = tmap.get(&ax.to_bytes_be()) {
                report(found, stop, k, idx);
                return;
            }
            // (2) GLV: β·x là toạ độ X của khoá λ·k (gần như miễn phí — 1 phép nhân)
            let bx = beta.mul(&ax);
            if let Some(&idx) = tmap.get(&bx.to_bytes_be()) {
                let kr = if k.ge_n() { k.sub_n() } else { k };
                report(found, stop, lam.mulmod_n(&kr), idx);
                return;
            }
        }
        // mỗi điểm phủ 2 khoá nhờ GLV (k và λ·k) -> đếm 2*W khoá đã kiểm
        tried.fetch_add((2 * W) as u64, Ordering::Relaxed);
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
        (
            1u64,
            "79be667ef9dcbbac55a06295ce870b07029bfcdb2dce28d959f2815b16f81798",
        ),
        (
            2,
            "c6047f9441ed7d6d3045406e95c07cd85c778e4b8cef3ca7abac09b95c709ee5",
        ),
        (
            3,
            "f9308a019258c31049344f85f89d5229b531c845836f99b08601f113bce036f9",
        ),
        (
            5,
            "2f8bde4d1a07209355b4a7250a5c5128e88b84bddc619ab7cba8d569b240efe4",
        ),
    ];
    let mut ok = true;
    for (k, exp) in vecs {
        let got = hex::encode(&scalar_mul_g(&U256::from_u64(k)).affine().0.to_bytes_be());
        let pass = got == exp;
        ok &= pass;
        println!(
            "{k}G x: {}",
            if pass {
                "OK".into()
            } else {
                format!("FAIL\n  got {got}\n  exp {exp}")
            }
        );
    }
    // GLV: β·(k·G).x phải bằng (λ·k·G).x với mọi k
    let beta = Fe { n: BETA };
    let lam = U256(LAMBDA);
    let mut glv_ok = true;
    for k in [1u64, 2, 3, 7, 123456789] {
        let ku = U256::from_u64(k);
        let x = scalar_mul_g(&ku).affine().0;
        let bx = beta.mul(&x);
        let lk = ku.mulmod_n(&lam); // k*λ mod n
        let x2 = scalar_mul_g(&lk).affine().0;
        if x2 != bx {
            glv_ok = false;
        }
    }
    println!("GLV β/λ: {}", if glv_ok { "OK" } else { "FAIL" });
    ok &= glv_ok;

    // GPU selftest (nếu máy có GPU): so x của k*G giữa GPU và CPU
    match gpu_init(&[1u64, 0, 0, 0]) {
        Ok(g) => {
            let ks: Vec<u64> = [1u64, 2, 3, 5]
                .iter()
                .flat_map(|&k| U256::from_u64(k).0)
                .collect();
            match g.selftest(&ks) {
                Ok(out) => {
                    let mut gok = true;
                    for (i, &k) in [1u64, 2, 3, 5].iter().enumerate() {
                        let cpu = scalar_mul_g(&U256::from_u64(k)).affine().0.n;
                        if out[i * 4..i * 4 + 4] != cpu {
                            gok = false;
                        }
                    }
                    println!("GPU k*G: {}", if gok { "OK" } else { "FAIL" });
                    ok &= gok;
                }
                Err(e) => println!("GPU selftest lỗi: {e}"),
            }
        }
        Err(_) => println!("GPU k*G: bỏ qua (không có GPU ở môi trường này)"),
    }

    if ok {
        println!("=> field, point & GLV ĐÚNG (khớp test vector)");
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
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let pid = std::process::id();
    let stack = &nanos as *const _ as usize;
    let h = sha256(format!("{nanos}-{pid}-{stack}").as_bytes());
    hex::encode(&h[..16])
}

fn read_state(path: &str) -> Option<(String, u64)> {
    let s = std::fs::read_to_string(path).ok()?;
    let seed = values_for_key(&s, "seed").into_iter().next()?;
    let off = num_for_key(&s, "offset").unwrap_or(0);
    if seed.is_empty() {
        None
    } else {
        Some((seed, off))
    }
}

// Parse targets: {"wallets":[{"address","x"}...]} hoặc {"xs":[...], "addrs":[...]}.
fn parse_targets(s: &str) -> (Vec<String>, Vec<String>) {
    if s.contains("\"wallets\"") {
        (values_for_key(s, "x"), values_for_key(s, "address"))
    } else {
        (array_for_key(s, "xs"), array_for_key(s, "addrs"))
    }
}

fn is_ws(b: u8) -> bool {
    b == b' ' || b == b'\n' || b == b'\r' || b == b'\t'
}
fn read_str(b: &[u8], mut i: usize) -> Option<(String, usize)> {
    while i < b.len() && is_ws(b[i]) {
        i += 1;
    }
    if i >= b.len() || b[i] != b'"' {
        return None;
    }
    i += 1;
    let start = i;
    while i < b.len() && b[i] != b'"' {
        i += 1;
    }
    Some((String::from_utf8_lossy(&b[start..i]).to_string(), i + 1))
}
fn find(hay: &[u8], needle: &[u8], from: usize) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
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
        while j < b.len() && is_ws(b[j]) {
            j += 1;
        }
        if j < b.len() && b[j] == b':' {
            j += 1;
            if let Some((v, e)) = read_str(b, j) {
                out.push(v);
                i = e;
                continue;
            }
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
        while j < b.len() && b[j] != b'[' {
            j += 1;
        }
        j += 1;
        loop {
            while j < b.len() && (is_ws(b[j]) || b[j] == b',') {
                j += 1;
            }
            if j >= b.len() || b[j] == b']' {
                break;
            }
            if b[j] == b'"' {
                if let Some((v, e)) = read_str(b, j) {
                    out.push(v);
                    j = e;
                    continue;
                }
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
    while j < b.len() && (is_ws(b[j]) || b[j] == b':') {
        j += 1;
    }
    let start = j;
    while j < b.len() && b[j].is_ascii_digit() {
        j += 1;
    }
    s[start..j].parse().ok()
}

fn grp(n: u64) -> String {
    let s = n.to_string();
    let bytes = s.as_bytes();
    let mut out = String::new();
    for (i, c) in bytes.iter().enumerate() {
        if i > 0 && (bytes.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(*c as char);
    }
    out
}
