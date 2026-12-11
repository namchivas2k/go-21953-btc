# rust-scanner-arm

Bản CPU của scanner secp256k1, **tối ưu cho ARM / Termux (Android)**.
Lõi `field.rs` / `ec.rs` / `sha256.rs` giữ nguyên bản đã kiểm chứng.

## Khác bản CPU gốc
1. **Build native**: `target-cpu=native` (NEON + lệnh nhân 64-bit), LTO fat, `codegen-units=1`, `panic=abort`, `strip`.
2. **Tra target nhanh**: bỏ `HashMap`+SipHash → mảng sort theo 8 byte đầu của X (đọc thẳng limb cao, binary search), xác nhận đủ 32 byte khi trùng prefix.
3. **GLV ×3**: mỗi điểm phủ `{k, λk, λ²k}` (thêm nhánh β²) thay vì chỉ `{k, λk}` → +50% coverage/điểm gần như miễn phí.
4. **Cửa sổ batch chỉnh được** (`--window`, mặc định 1024): ít lần nghịch đảo hơn.

> Đo thử (x86, 2 core): bản gốc ~6,06M → bản này ~11,1M key/s (~1,8×). Trên ARM còn thêm nhờ native.

## Build trên Termux
```
pkg update && pkg install rust
cd rust-scanner-arm
cargo build --release          # baseline aarch64, an toàn
```
> **KHÔNG dùng `target-cpu=native` trên điện thoại.** Android là big.LITTLE (nhân to/nhỏ khác
> feature); `native` dò theo nhân lúc build, chạy sang nhân khác là **"Illegal instruction"**.
> Phần nóng chỉ là nhân nguyên 64-bit (`mul`/`umulh`) — có sẵn mọi aarch64, nên baseline đã đủ nhanh.
>
> Nếu đã lỡ build bằng native và dính lỗi: `cargo clean && cargo build --release`.
> Muốn thử ép đúng chip (tự chịu rủi ro SIGILL): `RUSTFLAGS="-C target-cpu=cortex-a76" cargo build --release`.

## Dùng
```
./target/release/rust-scanner-arm --targets testdata.json --base <start_hex> --cores $(nproc) --no-state
```

| cờ | mặc định | nghĩa |
|---|---|---|
| `--targets <file>` | | JSON `{wallets:[{x,...}]}` hoặc `{xs:[...]}` |
| `--base <hex>` | seed ngẫu nhiên | ép điểm xuất phát (để test / quét dải cụ thể) |
| `--cores N` | tất cả core | số luồng |
| `--window W` | 1024 | số điểm mỗi batch (lớn hơn = ít nghịch đảo) |
| `--no-state` | | không lưu/đọc file resume |
| `--reset` | | bỏ qua state cũ, bắt đầu lại |
| `--out found.json` | found.json | file ghi khi trúng |
| `--selftest` | | kiểm field + GLV×3 + TargetSet |

## Mẹo ARM
- Chạy `--cores $(nproc)` để dùng hết nhân; điện thoại dễ **throttle nhiệt** → để mát, cắm sạc.
- Thử `--window 2048`/`4096` xem có nhanh hơn chút không (tùy cache).
- `cargo build --release` một lần, rồi chạy thẳng binary trong `target/release/` cho đỡ overhead.

> Nhắc: chỉ dò ra khi ví nằm trong dải hẹp quanh `--base`. Khoá toàn dải 2^256 là bất khả thi.
