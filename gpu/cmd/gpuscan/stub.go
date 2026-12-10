//go:build !cuda

package main

import "fmt"

func main() {
	fmt.Println("gpuscan cần build với CUDA. Dùng: ./gpu/build.sh (hoặc `make gpu-build`).")
	fmt.Println("Build thủ công: CGO_ENABLED=1 go build -tags cuda ./gpu/cmd/gpuscan")
}
