// gen-testdata — sinh N ví secp256k1 làm TEST DATA cho scanner.
// - Mỗi ví: address (P2PKH uncompressed), x (toạ độ X), pkscript (P2PK), kèm cờ findable.
// - `start_hex`: điểm xuất phát; `findable` ví đầu được đặt tại start_hex + offset nhỏ,
//   nên scanner chạy `--base <start_hex>` sẽ dò ra (để kiểm end-to-end). Các ví còn lại
//   khoá ngẫu nhiên toàn dải (decoy, không dò ra).
// Ghi: testdata.json (đúng format scanner đọc wallets[].x) + secret_testdata.txt (đối chiếu).
mod ec;
mod field;
mod ripemd160;
mod sha256;

use ec::{scalar_mul_g, U256};
use field::Fe;
use ripemd160::ripemd160;
use sha256::sha256;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 { let mut x = self.0; x ^= x << 13; x ^= x >> 7; x ^= x << 17; self.0 = x; x }
    fn u256(&mut self) -> U256 { let mut n = [0u64; 4]; for i in 0..4 { n[i] = self.next(); } let v = U256(n); if v.ge_n() { v.sub_n() } else { v } }
    fn below(&mut self, m: u64) -> u64 { if m == 0 { 0 } else { self.next() % m } }
}
fn arg(name: &str) -> Option<String> { let a: Vec<String> = std::env::args().collect(); a.iter().position(|x| x == name).and_then(|i| a.get(i + 1).cloned()) }
fn hexbytes(b: &[u8]) -> String { let mut s = String::with_capacity(b.len() * 2); for v in b { s.push_str(&format!("{v:02x}")); } s }

const B58: &[u8] = b"123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
fn base58check(payload: &[u8]) -> String {
    let c = sha256(&sha256(payload));
    let mut full = payload.to_vec();
    full.extend_from_slice(&c[..4]);
    // big-int base58
    let mut digits: Vec<u8> = Vec::new();
    let mut num = full.clone();
    // chuyển num (big-endian) sang base58 bằng chia liên tiếp
    let mut start = 0;
    while start < num.len() && num[start] == 0 { start += 1; }
    let mut n = num[start..].to_vec();
    while !n.is_empty() {
        let mut rem = 0u32;
        let mut q: Vec<u8> = Vec::new();
        for &b in n.iter() {
            let acc = (rem << 8) | b as u32;
            let d = acc / 58; rem = acc % 58;
            if !q.is_empty() || d != 0 { q.push(d as u8); }
        }
        digits.push(rem as u8);
        n = q;
    }
    let _ = &mut num;
    let mut out = String::new();
    for _ in 0..start { out.push('1'); } // mỗi byte 0x00 đầu -> '1'
    for &d in digits.iter().rev() { out.push(B58[d as usize] as char); }
    out
}

// khoá k -> (address uncompressed, x_hex, pkscript_hex)
fn wallet_of(k: &U256) -> (String, String, String) {
    let (x, y) = scalar_mul_g(k).affine();
    let xb = x.to_bytes_be();
    let yb = y.to_bytes_be();
    let mut pub_unc = Vec::with_capacity(65);
    pub_unc.push(0x04); pub_unc.extend_from_slice(&xb); pub_unc.extend_from_slice(&yb);
    let h160 = ripemd160(&sha256(&pub_unc));
    let mut payload = Vec::with_capacity(21);
    payload.push(0x00); payload.extend_from_slice(&h160);
    let addr = base58check(&payload);
    let mut script = Vec::with_capacity(67);
    script.push(0x41); script.extend_from_slice(&pub_unc); script.push(0xac);
    (addr, hexbytes(&xb), hexbytes(&script))
}

fn main() {
    // self-check địa chỉ (test vector đã biết) để chắc ripemd160 + base58 đúng
    if std::env::args().any(|a| a == "--selftest") {
        let key = U256::from_hex("09eb793a23707441cd1624626be68b2219b8d943de10717fb1c6bf12be7eb5f5");
        let (addr, _, _) = wallet_of(&key);
        let want = "1NfKHsieAfHwgd6qnuzZVE64yFBnBwr3Hm";
        println!("addr   = {addr}");
        println!("expect = {want}");
        println!("{}", if addr == want { "OK: ripemd160 + base58 ĐÚNG" } else { "SAI" });
        return;
    }

    let n: usize = arg("--n").and_then(|s| s.parse().ok()).unwrap_or(10);
    let findable: usize = arg("--findable").and_then(|s| s.parse().ok()).unwrap_or(2).min(n);
    let win_bits: u32 = arg("--window-bits").and_then(|s| s.parse().ok()).unwrap_or(20);
    let out = arg("--out").unwrap_or_else(|| "testdata.json".into());
    let window = 1u64 << win_bits;

    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos() as u64 | 1;
    let mut rng = Rng(seed ^ 0x9e3779b97f4a7c15);

    let base = rng.u256(); // start_hex
    let start_hex = base.to_hex();

    let mut rows: Vec<(bool, U256, String, String, String)> = Vec::new(); // (findable,key,addr,x,script)
    for i in 0..n {
        let (key, f) = if i < findable {
            (base.add_u64(1 + rng.below(window)), true) // trong [start_hex+1, start_hex+window]
        } else {
            (rng.u256(), false) // ngẫu nhiên toàn dải
        };
        let (addr, x, script) = wallet_of(&key);
        rows.push((f, key, addr, x, script));
    }

    // JSON (đúng format scanner đọc: wallets[].x), kèm start_hex + window
    let mut js = String::new();
    js.push_str(&format!("{{\n  \"start_hex\": \"{start_hex}\",\n  \"window_bits\": {win_bits},\n  \"wallets\": [\n"));
    for (idx, (f, _k, addr, x, script)) in rows.iter().enumerate() {
        js.push_str(&format!(
            "    {{ \"address\": \"{addr}\", \"x\": \"{x}\", \"pkscript\": \"{script}\", \"findable\": {f} }}{}\n",
            if idx + 1 < rows.len() { "," } else { "" }
        ));
    }
    js.push_str("  ]\n}\n");
    std::fs::write(&out, &js).expect("write json");

    let mut sec = String::new();
    sec.push_str(&format!("start_hex = {start_hex}\n"));
    for (f, k, addr, _x, _s) in &rows { sec.push_str(&format!("{}  key={}  {}\n", if *f { "[FINDABLE]" } else { "[decoy]   " }, k.to_hex(), addr)); }
    std::fs::write("secret_testdata.txt", &sec).expect("write secret");

    println!("Đã sinh {n} ví ({findable} findable trong [start_hex, start_hex+2^{win_bits}], {} decoy):", n - findable);
    for (f, _k, addr, _x, _s) in &rows { println!("  {} {}", if *f { "F" } else { " " }, addr); }
    println!("\n  start_hex : {start_hex}");
    println!("  file      : {out}   (secret_testdata.txt để đối chiếu)");
    println!("\nDò thử (scanner dò từ start_hex sẽ gặp ví findable):");
    println!("  cd ../rust-scanner     && cargo run --release -- --targets ../gen-testdata/{out} --base {start_hex} --no-state");
    println!("  cd ../rust-scanner-gpu && cargo run --release -- --targets ../gen-testdata/{out} --base {start_hex}");
}
