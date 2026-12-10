# rust-scanner-gpu — bản GPU (CUDA qua cudarc), clone từ rust-scanner

Cùng logic/field đã validate của bản CPU, nhưng vòng dò chạy trên **GPU NVIDIA**:
kernel secp256k1 (field 4×u64 + batch inversion + GLV) biên dịch **runtime bằng nvrtc**,
host điều phối bằng crate `cudarc`. Giữ nguyên field CPU để **verify + selftest**.

## Trạng thái
- Phần host (cudarc) đã **compile sạch** và `--selftest` phần CPU+GLV **OK**.
- Kernel CUDA **chưa chạy trên phần cứng ở môi trường dev** → BẮT BUỘC `--selftest`
  trên máy có GPU (phải thấy dòng `GPU k*G: OK`) trước khi tin kết quả dò.

## Yêu cầu
- GPU NVIDIA + driver, CUDA toolkit (cần `nvrtc` + `libcuda`), mạng để `cargo` tải `cudarc`.
- Trong `Cargo.toml`, feature CUDA đang pin `cuda-12060`. **Đổi cho khớp CUDA của mày**
  (vd `cuda-12040`), hoặc thay bằng `cuda-version-from-build-system` nếu có `nvcc` lúc build.

## Build & chạy
```
cd rust-scanner-gpu
cargo build --release
./target/release/rust-scanner-gpu --selftest                 # phải thấy "GPU k*G: OK"
./target/release/rust-scanner-gpu --targets ../target_origin.json
./target/release/rust-scanner-gpu --targets ../target.json --cpu   # ép chạy CPU (fallback)
```
Cờ: `--targets <file>` (bắt buộc), `--cores N` (chỉ đường CPU), `--state/--out/--reset/--no-state/--base <hex>`,
`--cpu` (chạy CPU thay vì GPU), `--selftest`.

## Cơ chế
- Host sắp xếp tập X mục tiêu, nạp lên device; kernel **binary-search** mỗi ứng viên
  (nên 1 ví hay 21.953 ví tốc độ gần như nhau).
- Mỗi thread: `start = base + tid*steps`, đi tuần tự bước nhảy = số thread, cửa sổ 64
  điểm + batch inversion; mỗi điểm kiểm cả `x` và `β·x` (GLV) → phủ 2 khoá.
- Trúng: kernel trả khoá (β-hit thì `λ·k mod n`); host verify bằng field CPU rồi ghi `found.json`.
- Tinh chỉnh: `GPU_THREADS`, `GPU_STEPS` trong `src/main.rs`; `GPU_BATCH` trong `src/kernel.rs`.

## Lưu ý
- Dải 2^256 vẫn vô vọng dù GPU; GPU chỉ đổi hằng số. Có ý nghĩa khi dải hẹp + Kangaroo.
- `unsigned __int128` trong kernel cần nvrtc CUDA ≥ 12; nếu lỗi, sửa `fe_mul`/reduce sang `__umul64hi`.

## Tối ưu kernel (đợt 2)
- **Nghịch đảo field bằng addition chain** chuẩn secp256k1 (~255 bình phương + 15 nhân)
  thay cho Fermat (~255 bp + ~223 nhân) → cắt ~14% tổng phép nhân.
- **GLV mở rộng ×3**: mỗi điểm kiểm cả `x`, `β·x` và `β²·x` (quan hệ k, λk, λ²k) → phủ
  3 khoá/điểm, chỉ tốn thêm 1 phép nhân + 1 tra bảng. Bộ đếm key/s đếm theo số khoá đã kiểm.
- Bỏ một `fe_redp` thừa trong `fe_mul`/`fe_add`.
- Hai thay đổi toán (addition chain, β²/λ²) đã được kiểm chứng trên bản CPU (khớp Fermat
  và khớp quan hệ endomorphism) trước khi port; `--selftest` trên GPU (`GPU k*G: OK`)
  xác nhận lại inverse mới.

Kỳ vọng tổng: ~**1.6–1.7×** so với bản GPU trước (×1.15 từ inverse, ×~1.45 từ GLV ×3).

## Còn tối ưu được nữa (chưa làm — rủi ro cao)
- **Field bằng PTX carry-chain** (`add.cc/addc.cc/mad.lo.cc/mad.hi.cc`) thay `unsigned __int128`:
  đây là đòn lớn nhất còn lại (~2–3× cho `fe_mul`/`fe_add`), nhưng là inline PTX, **không
  test được nếu không có GPU** — phải `--selftest` trên máy thật để bắt lỗi carry.
