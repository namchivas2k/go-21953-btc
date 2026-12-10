# bun-scanner — bản Bun CLI của scanner secp256k1 (port từ browser/index.html)

Giữ NGUYÊN logic bản browser: EC BigInt (Jacobian + mixed add), mỗi worker đi tuần
tự với bước nhảy = số worker (interleave), cửa sổ 256 điểm + **Montgomery batch
inversion** (1 nghịch đảo cho cả cửa sổ) rồi tra `Set`. `base = SHA256(seed)` ngẫu
nhiên, `offset` lũy tiến lưu ra state để resume (thay cho localStorage).

## Chạy
```
bun run scan.ts --targets <file.json> [--cores N] [--reset] [--no-state] \
                [--state sat-state.json] [--out found.json]
```

- `--targets` nhận một trong hai dạng:
  - `{"wallets":[{"address","x"}, ...]}` — chính là output `target.json` của
    `go run ./cmd/gen` ở project Go cạnh bên.
  - `{"xs":["<hex toạ độ X>", ...], "addrs":["..."]}` (addrs tuỳ chọn).
- `--cores` mặc định = số core (navigator.hardwareConcurrency).
- Không có `--reset`/`--no-state`: resume từ `sat-state.json` (seed + offset).
- `--reset`: bốc vùng dò mới (seed mới, offset 0).
- `--no-state`: không đọc/ghi state (mỗi lần chạy random, không resume).
- Trúng: kiểm chứng (dựng lại public key) rồi ghi `found.json` và thoát.

## Thử nhanh (ví tự sinh)
```
cd ..            # vào project Go
go run ./cmd/gen # tạo target.json (10 ví tự sinh)
cd bun-scanner
bun run scan.ts --targets ../target.json --no-state
```

## Lưu ý thực tế
Dò ngẫu nhiên/tuần tự trên toàn dải 2^256 là **vô vọng** — đây là công cụ học
thuật, chạy trên ĐÚNG tập mục tiêu mày nạp vào. Hãy dùng ví tự sinh để thử.
Cần Bun >= 1.0.
