#!/usr/bin/env bash
# Build phần GPU: nvcc biên dịch kernel -> thư viện tĩnh, rồi go build -tags cuda.
# Yêu cầu: CUDA Toolkit (nvcc) + card NVIDIA. Chỉnh CUDA_ARCH cho đúng card của mày.
#   RTX 20xx=sm_75  RTX 30xx=sm_86  RTX 40xx=sm_89  (xem `nvidia-smi` / tài liệu).
set -euo pipefail
cd "$(dirname "$0")"                 # gpu/
CUDA_ARCH="${CUDA_ARCH:-sm_75}"
CUDA_LIB="${CUDA_LIB:-/usr/local/cuda/lib64}"

echo "[1/2] nvcc -> cuda/libsecp_scan.a (arch=$CUDA_ARCH)"
nvcc -O3 -arch="$CUDA_ARCH" --compiler-options -fPIC -lib cuda/scan.cu -o cuda/libsecp_scan.a

cd ..                                # project root
echo "[2/2] go build -tags cuda -> bin/gpuscan"
CGO_ENABLED=1 go build -tags cuda -o bin/gpuscan ./gpu/cmd/gpuscan
echo "xong. Validate: ./bin/gpuscan -selftest   |   Dò: ./bin/gpuscan"
