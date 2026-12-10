# gpu/ — bản dò secp256k1 trên GPU NVIDIA (CUDA)

Tách riêng khỏi phần CPU. Go lo điều phối (nạp `target.json`, bốc điểm xuất phát,
nhận kết quả, ghi `exit.txt`); kernel CUDA lo số học field + điểm EC + batch inversion.

## ⚠️ Trạng thái: SCAFFOLD, chưa kiểm nghiệm trên phần cứng
Field/point trong `cuda/secp256k1.cuh` được viết theo công thức chuẩn nhưng **chưa
chạy trên GPU thật**. BẮT BUỘC validate trước khi tin:

```
./gpu/build.sh
./bin/gpuscan -selftest        # so X của k*G giữa GPU và CPU internal/curve
```
`-selftest` OK thì mới dùng để dò. FAIL nghĩa là còn bug ở field (thường là
`fe_mul`/`fe_reduce512` — xem ghi chú `__int128` bên dưới).

## Yêu cầu
- Card NVIDIA + CUDA Toolkit (`nvcc`), `CGO_ENABLED=1`, GCC/Clang cho cgo.
- `fe_mul` dùng `unsigned __int128` trong device code → cần nvcc đủ mới (CUDA ≥ 11.5).
  Nếu nvcc báo không hỗ trợ `__int128`, thay `fe_mul`/`fe_reduce512` bằng bản dựng
  trên `__umul64hi` (TODO).

## Build & chạy
```
./gpu/build.sh                 # hoặc: make gpu-build   (ở thư mục gốc)
./bin/gpuscan -selftest         # validate kernel
./bin/gpuscan                   # dò thật (cần target.json từ `go run ./cmd/gen`)
```
Chỉnh kiến trúc card: `CUDA_ARCH=sm_86 ./gpu/build.sh`.

## Kiến trúc
- `cuda/secp256k1.cuh` : field mod p (add/sub/mul/sqr/inv Fermat), điểm Jacobian
  (double, mixed-add, full-add, scalar-mul), toạ độ X affine.
- `cuda/scan.cu` : `scan_kernel` (mỗi thread: `k*G` một lần rồi quét tuần tự + batch
  inversion lô `GPU_BATCH`), `selftest_kernel`, và lớp host C `secp_gpu_*`.
- `cuda/scan.h` : API C (extern "C") cho cgo.
- `bridge.go` (`//go:build cuda`) : cgo, đổi `*big.Int` ↔ 4 limb uint64.
- `run.go` (`//go:build cuda`) : nạp ví, bốc start ngẫu nhiên mỗi thread, lặp từng wave.
- `cmd/gpuscan` : lệnh chạy; `stub.go` (`//go:build !cuda`) để build mặc định không vỡ.

## Tinh chỉnh hiệu năng
- `gpu.NumThreads`, `gpu.StepsPerWave` trong `run.go` (mặc định 16384 × 1024).
- `GPU_BATCH` trong `secp256k1.cuh` (mặc định 64) — lớn hơn thì ít nghịch đảo hơn
  nhưng tốn local memory/thread.
- Nhiều ví: hiện so khớp tuyến tính trong kernel; nhiều mục tiêu nên thay bằng
  bloom filter / bảng băm trên device.

## Thực tế
Dò random toàn dải 2^256 kể cả trên GPU vẫn **vô vọng** (lâu hơn tuổi vũ trụ). GPU
chỉ đổi cuộc chơi khi dải bị thu hẹp + thuật toán √n (Kangaroo/BSGS). Đây là khung
để thí nghiệm, không phải công cụ phá ví thật.

## Chạy trên WSL2 (Windows)
Native Windows vướng cl.exe (nvcc) vs mingw (cgo). Dễ nhất là build trong WSL2:
1. Windows: cài driver NVIDIA mới (có hỗ trợ WSL CUDA). KHÔNG cài driver trong WSL.
2. WSL Ubuntu:
   ```
   sudo apt update && sudo apt install -y build-essential
   # CUDA toolkit bản WSL của NVIDIA (chọn đúng distro trên trang CUDA Downloads > WSL-Ubuntu)
   # Go cho Linux (tải go.dev/dl, KHÔNG dùng go.exe của Windows)
   export PATH=$PATH:/usr/local/go/bin:/usr/local/cuda/bin
   ```
3. Kiểm GPU trong WSL: `nvidia-smi` phải thấy card.
4. Build & chạy (project nằm ở ổ Windows):
   ```
   cd /mnt/d/Code/go-21953-btc
   CUDA_ARCH=sm_75 ./gpu/build.sh    # đổi sm_* cho đúng card
   ./bin/gpuscan -selftest
   ./bin/gpuscan
   ```
Lưu ý: dùng `go` và `gcc` của Linux trong WSL (không phải bản Windows). `libcuda.so`
đến từ driver Windows qua `/usr/lib/wsl/lib` (WSL tự cấu hình), `libcudart` từ toolkit.
