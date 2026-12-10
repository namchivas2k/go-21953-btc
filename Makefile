# Makefile cho go-21953-btc
# Dùng: make gen  -> sinh 10 ví demo + target.json
#       make scan -> dò lại cả 10 ví từ target.json

.PHONY: gen scan build tidy

# Sinh 10 ví demo tự sinh + target.json (ghi đè secret/private_key.txt).
gen:
	go run ./cmd/gen

# Dò toàn bộ ví trong target.json.
scan:
	go run ./cmd/scan

# Build cả hai lệnh ra thư mục bin/.
build:
	go build -o bin/gen ./cmd/gen
	go build -o bin/scan ./cmd/scan

# Tải/dọn dependency.
tidy:
	go mod tidy

# ----- GPU (CUDA) — cần nvcc + card NVIDIA; xem gpu/README.md -----
.PHONY: gpu-build gpu-selftest gpu-scan

gpu-build:
	./gpu/build.sh

gpu-selftest: gpu-build
	./bin/gpuscan -selftest

gpu-scan:
	./bin/gpuscan
