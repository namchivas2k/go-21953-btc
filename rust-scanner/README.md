# rust-scanner — bản Rust (field 4×u64 viết tay) port từ Bun CLI

Giữ NGUYÊN logic bản browser/Bun: `base = SHA256(seed)`, N thread, thread i bắt đầu
ở `base+offset+i` bước nhảy = N (interleave), cửa sổ 256 điểm + **Montgomery batch
inversion**, tra `HashMap` mục tiêu, `offset` lũy tiến lưu state để resume.

Khác biệt cốt lõi với Go/Bun: **field secp256k1 viết tay bằng 4×u64** (không cấp phát
heap trong vòng nóng, nhân qua u128) thay cho big.Int/BigInt → nhanh hơn nhiều lần.

Không phụ thuộc crate ngoài (tự SHA-256 + parse targets + thread std) → build offline.

## Build & chạy
```
cd rust-scanner
cargo build --release
./target/release/rust-scanner --selftest                      # validate field vs test vector
./target/release/rust-scanner --targets ../target.json        # dò (có resume sat-state.json)
```
Cờ: `--targets <file>` (bắt buộc), `--cores N`, `--state <file>`, `--out <file>`,
`--reset` (vùng dò mới), `--no-state` (không resume), `--base <hex>` (ép điểm xuất phát / quét dải cụ thể), `--selftest`.

`--targets` nhận `{"wallets":[{"address","x"}...]}` (output `go run ./cmd/gen`) hoặc
`{"xs":["<hex X>"...], "addrs":[...]}`.

## Hiệu năng (đo trong môi trường test)
| Bản | key/s/core (hiệu dụng) |
|---|---|
| Go `math/big` | ~88k |
| Bun BigInt | ~271k |
| Rust 4×u64 | ~2.3M |
| **Rust 4×u64 + GLV** | ~**4.4M** |

Tối ưu GLV (endomorphism): mỗi điểm tính được phủ **2 khoá** (`k` và `λ·k mod n`) nhờ
tính chất `λ·P = (β·x, y)` của secp256k1 — chỉ tốn thêm 1 phép nhân + 1 lần tra map cho
ứng viên `β·x`. Bộ đếm key/s tính theo **số khoá đã kiểm** (2 mỗi điểm). Validate bằng
`--selftest` (dòng `GLV β/λ: OK`).

## Lưu ý
- Ctrl+C không có handler (std thuần) nên state được lưu mỗi giây; thoát mất ≤1s tiến độ.
- Dò toàn dải 2^256 vẫn vô vọng — công cụ học thuật, chạy trên ĐÚNG tập mục tiêu nạp vào
  (dùng ví tự sinh từ `cmd/gen`).
