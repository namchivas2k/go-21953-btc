//go:build cuda

// run.go — điều phối phía Go: nạp ví mục tiêu từ scanner, mỗi lần chạy bốc một điểm
// xuất phát NGẪU NHIÊN rồi TĂNG DẦN (không lưu ra file), gọi kernel từng "wave".
package gpu

import (
	"crypto/rand"
	"fmt"
	"math/big"
	"strings"
	"time"

	"go-21953-btc/internal/curve"
	"go-21953-btc/internal/scanner"
)

// Tunables: tổng thread mỗi wave và số bước mỗi thread. Mỗi wave phủ NumThreads*StepsPerWave key.
var (
	NumThreads   = 1 << 14 // 16384
	StepsPerWave = uint64(1024)

	// MaxUtilPercent giới hạn mức dùng GPU theo kiểu duty-cycle: sau mỗi wave, host
	// ngủ một nhịp tỉ lệ để GPU trung bình chỉ bận ~MaxUtilPercent%. 100 = không ghìm.
	MaxUtilPercent = 100
)

func trimHex(s string) string {
	s = strings.TrimSpace(s)
	return strings.TrimPrefix(strings.TrimPrefix(s, "0x"), "0X")
}

// Run dò tới khi khớp một ví thì trả về (index ví, private key, tổng key đã thử).
// onProgress (có thể nil) được gọi sau mỗi wave với tổng key đã thử.
func Run(onProgress func(tried uint64)) (idx int, key *big.Int, tried uint64, err error) {
	if scanner.InitErr != nil {
		return -1, nil, 0, scanner.InitErr
	}
	xs := make([]*big.Int, len(scanner.Wallets))
	for i, w := range scanner.Wallets {
		v, ok := new(big.Int).SetString(trimHex(w.X), 16)
		if !ok {
			return -1, nil, 0, fmt.Errorf("ví %q có X không hợp lệ", w.Address)
		}
		xs[i] = v
	}
	if err := initTargets(xs); err != nil {
		return -1, nil, 0, err
	}
	defer freeGPU()

	stepBig := new(big.Int).SetUint64(StepsPerWave)
	blockSize := new(big.Int).Mul(big.NewInt(int64(NumThreads)), stepBig) // số key mỗi wave

	// Bốc điểm xuất phát ngẫu nhiên MỘT LẦN cho lần chạy này, rồi tăng dần.
	rnd, e := rand.Int(rand.Reader, new(big.Int).Sub(curve.N, big.NewInt(1)))
	if e != nil {
		return -1, nil, 0, e
	}
	base := rnd.Add(rnd, big.NewInt(1))
	starts := make([]*big.Int, NumThreads)
	off := new(big.Int)
	for {
		if base.Cmp(curve.N) >= 0 { // quét hết dải -> quay vòng về 1
			fmt.Println("quét hết dải -> quay vòng về 1")
			base.SetInt64(1)
		}
		// thread i quét [base + i*StepsPerWave, +StepsPerWave): liền nhau, không chồng.
		for i := range starts {
			off.Mul(big.NewInt(int64(i)), stepBig)
			starts[i] = new(big.Int).Add(base, off)
		}
		waveStart := time.Now()
		fi, fk, found, e := scanWave(starts, StepsPerWave)
		if e != nil {
			return -1, nil, tried, e
		}
		busy := time.Since(waveStart)
		base.Add(base, blockSize) // tăng dần qua khối vừa quét
		tried += uint64(NumThreads) * StepsPerWave
		if onProgress != nil {
			onProgress(tried)
		}
		if found {
			return fi, fk, tried, nil
		}
		// Duty-cycle: ngủ sao cho tỉ lệ bận/(bận+ngủ) ≈ MaxUtilPercent%.
		if MaxUtilPercent > 0 && MaxUtilPercent < 100 {
			time.Sleep(time.Duration(float64(busy) * (100.0/float64(MaxUtilPercent) - 1.0)))
		}
	}
}
