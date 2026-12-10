// Package gpu chứa bản dò secp256k1 chạy trên GPU NVIDIA (CUDA).
//
// MẶC ĐỊNH KHÔNG build (cần CUDA toolkit + nvcc). Toàn bộ code thật nằm sau build
// tag `cuda`, nên `go build ./...` thường vẫn xanh trên máy không có GPU.
//
// Build & chạy:
//
//	./gpu/build.sh           # nvcc biên dịch kernel + go build -tags cuda
//	./bin/gpuscan -selftest   # validate field/point GPU so với CPU internal/curve
//	./bin/gpuscan             # dò thật (random cursor rồi tăng dần — xem README)
//
// CẢNH BÁO: kernel CUDA là scaffold, CHƯA kiểm nghiệm trên phần cứng. Chạy -selftest
// trước khi tin kết quả. Xem gpu/README.md.
package gpu
