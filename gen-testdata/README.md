# gen-testdata

Sinh ví secp256k1 làm **test data** cho scanner (rust-scanner / rust-scanner-gpu).

Sinh N ví, trong đó vài ví "findable" được đặt khoá **ngay sau `start_hex`**
(trong cửa sổ `2^window_bits`), còn lại là decoy khoá ngẫu nhiên toàn dải.
Scanner chạy từ `--base <start_hex>` sẽ dò ra ví findable → kiểm tra toàn mạch.

Mỗi ví có: `address` (P2PKH uncompressed), `x` (toạ độ X), `pkscript` (P2PK), `findable`.

## Build
```
cargo build --release
```

## Dùng
```
# mặc định: 10 ví, 2 findable, cửa sổ 2^20
./target/release/gen-testdata

# tuỳ chỉnh
./target/release/gen-testdata --n 10 --findable 2 --window-bits 20 --out testdata.json

# kiểm địa chỉ đúng (test vector)
./target/release/gen-testdata --selftest
```

Xuất:
- `testdata.json` — `{ start_hex, window_bits, wallets:[{address,x,pkscript,findable}] }`
  (scanner đọc `wallets[].x`)
- `secret_testdata.txt` — start_hex + khoá private từng ví để đối chiếu (KHÔNG commit/chia sẻ)

## Dò thử
```
cd ../rust-scanner
cargo run --release -- --targets ../gen-testdata/testdata.json --base <start_hex> --no-state

cd ../rust-scanner-gpu
cargo run --release -- --targets ../gen-testdata/testdata.json --base <start_hex>
```
`start_hex` nằm ở đầu `testdata.json` và trong output khi gen.

## Cờ
| cờ | mặc định | nghĩa |
|---|---|---|
| `--n` | 10 | tổng số ví |
| `--findable` | 2 | số ví đặt sau start_hex (dò ra được) |
| `--window-bits` | 20 | findable nằm trong [start_hex, start_hex+2^bits] |
| `--out` | testdata.json | file xuất |
| `--selftest` | | kiểm ripemd160+base58 bằng test vector |

> Chỉ dò ra được vì findable nằm trong dải hẹp quanh start_hex. Khoá toàn dải 2^256 là bất khả thi.
