//go:build cuda

// bridge.go — cầu cgo sang thư viện CUDA (gpu/cuda/libsecp_scan.a).
// Khoá/toạ độ qua lại dạng 4 limb uint64 little-endian.
package gpu

/*
#cgo CFLAGS: -I${SRCDIR}/cuda
#cgo LDFLAGS: -L${SRCDIR}/cuda -lsecp_scan -L/usr/local/cuda/lib64 -Wl,-rpath,/usr/local/cuda/lib64 -lcudart -lstdc++
#include "scan.h"
*/
import "C"

import (
	"encoding/binary"
	"fmt"
	"math/big"
)

func limbsFromInt(x *big.Int) [4]uint64 {
	var b [32]byte
	x.FillBytes(b[:]) // big-endian, pad 32
	var l [4]uint64
	for i := 0; i < 4; i++ {
		off := 32 - (i+1)*8
		l[i] = binary.BigEndian.Uint64(b[off : off+8])
	}
	return l
}

func intFromLimbs(l [4]uint64) *big.Int {
	var b [32]byte
	for i := 0; i < 4; i++ {
		off := 32 - (i+1)*8
		binary.BigEndian.PutUint64(b[off:off+8], l[i])
	}
	return new(big.Int).SetBytes(b[:])
}

func initTargets(xs []*big.Int) error {
	n := len(xs)
	if n == 0 {
		return fmt.Errorf("không có ví mục tiêu")
	}
	limbs := make([]C.ulonglong, n*4)
	for i, x := range xs {
		l := limbsFromInt(x)
		for j := 0; j < 4; j++ {
			limbs[i*4+j] = C.ulonglong(l[j])
		}
	}
	if rc := C.secp_gpu_init(&limbs[0], C.int(n)); rc != 0 {
		return fmt.Errorf("secp_gpu_init lỗi rc=%d", int(rc))
	}
	return nil
}

func scanWave(starts []*big.Int, steps uint64) (idx int, key *big.Int, found bool, err error) {
	n := len(starts)
	limbs := make([]C.ulonglong, n*4)
	for i, s := range starts {
		l := limbsFromInt(s)
		for j := 0; j < 4; j++ {
			limbs[i*4+j] = C.ulonglong(l[j])
		}
	}
	var fk [4]C.ulonglong
	var fi C.int
	rc := C.secp_gpu_scan(&limbs[0], C.int(n), C.ulonglong(steps), &fk[0], &fi)
	if rc < 0 {
		return -1, nil, false, fmt.Errorf("secp_gpu_scan lỗi rc=%d", int(rc))
	}
	if rc == 1 {
		var l [4]uint64
		for j := 0; j < 4; j++ {
			l[j] = uint64(fk[j])
		}
		return int(fi), intFromLimbs(l), true, nil
	}
	return -1, nil, false, nil
}

func freeGPU() { C.secp_gpu_free() }

// SelfTest tính toạ độ X affine của k*G trên GPU cho từng k, trả về để so với CPU.
func SelfTest(ks []*big.Int) ([]*big.Int, error) {
	n := len(ks)
	in := make([]C.ulonglong, n*4)
	for i, k := range ks {
		l := limbsFromInt(k)
		for j := 0; j < 4; j++ {
			in[i*4+j] = C.ulonglong(l[j])
		}
	}
	out := make([]C.ulonglong, n*4)
	if rc := C.secp_gpu_selftest(&in[0], C.int(n), &out[0]); rc != 0 {
		return nil, fmt.Errorf("secp_gpu_selftest lỗi rc=%d", int(rc))
	}
	res := make([]*big.Int, n)
	for i := 0; i < n; i++ {
		var l [4]uint64
		for j := 0; j < 4; j++ {
			l[j] = uint64(out[i*4+j])
		}
		res[i] = intFromLimbs(l)
	}
	return res, nil
}
