//go:build cuda

// gpuscan — dò ví trên GPU (CUDA). Build qua ./gpu/build.sh.
//
//	-selftest : so toạ độ X của k*G giữa GPU và CPU (internal/curve) để validate kernel.
//	(mặc định): bốc cursor ngẫu nhiên rồi tăng dần, khớp thì ghi exit.txt.
package main

import (
	"flag"
	"fmt"
	"math/big"
	"os"
	"time"

	"go-21953-btc/gpu"
	"go-21953-btc/internal/btcaddr"
	"go-21953-btc/internal/curve"
	"go-21953-btc/internal/scanner"
)

const ExitFile = "exit.txt"

func main() {
	selftest := flag.Bool("selftest", false, "so GPU với CPU rồi thoát")
	n := flag.Int("n", 2000, "số scalar cho selftest")
	util := flag.Int("util", 100, "giới hạn mức dùng GPU theo % (duty-cycle, 1..100)")
	steps := flag.Int("steps", 0, "số bước/wave; 0 = mặc định. Nhỏ hơn => ghì GPU mượt hơn")
	flag.Parse()

	if *util < 1 {
		*util = 1
	}
	if *util > 100 {
		*util = 100
	}
	gpu.MaxUtilPercent = *util
	if *steps > 0 {
		gpu.StepsPerWave = uint64(*steps)
	}

	if *selftest {
		runSelfTest(*n)
		return
	}

	if scanner.InitErr != nil {
		fmt.Println(scanner.InitErr)
		os.Exit(1)
	}
	if len(scanner.Wallets) == 0 {
		fmt.Println("target.json không có ví nào.")
		os.Exit(1)
	}

	fmt.Printf("Mục tiêu : %d ví | GPU: %d thread x %d bước/wave | giới hạn %d%%\n",
		len(scanner.Wallets), gpu.NumThreads, gpu.StepsPerWave, gpu.MaxUtilPercent)
	fmt.Println("Bốc điểm xuất phát ngẫu nhiên rồi tăng dần. Ctrl+C để dừng...")
	fmt.Println()

	started := time.Now()
	last := started
	idx, key, tried, err := gpu.Run(func(t uint64) {
		if time.Since(last) < 500*time.Millisecond {
			return
		}
		last = time.Now()
		el := time.Since(started).Seconds()
		if el < 0.001 {
			el = 0.001
		}
		fmt.Printf("\rĐã dò %d key, %.0f key/s   ", t, float64(t)/el)
	})
	fmt.Println()
	if err != nil {
		fmt.Println("Lỗi:", err)
		os.Exit(1)
	}

	w := scanner.Wallets[idx]
	pub := curve.ScalarMult(key, curve.BaseG())
	gotAddr := btcaddr.AddressFromPubKey(btcaddr.UncompressedPubKey(pub.X, pub.Y))
	verified := gotAddr == w.Address

	if f, e := os.Create(ExitFile); e == nil {
		s := "ok"
		if !verified {
			s = "VERIFY-FAIL"
		}
		fmt.Fprintf(f, "%s\t%s\t%s\n", w.Address, key.Text(16), s)
		f.Sync()
		f.Close()
	}

	status := "KHỚP"
	if !verified {
		status = "KHÔNG khớp (kernel sai? chạy -selftest)"
	}
	fmt.Printf("=== KHỚP ví sau %s (%d key đã thử) ===\n", time.Since(started), tried)
	fmt.Printf("  %s\n  private key = %s  (verify: %s)\n", w.Address, key.Text(16), status)
	fmt.Printf("\nĐã lưu vào %s\n", ExitFile)
}

// runSelfTest tính X của k*G cho k=1..n trên GPU rồi so với CPU internal/curve.
func runSelfTest(n int) {
	ks := make([]*big.Int, n)
	for i := 0; i < n; i++ {
		ks[i] = big.NewInt(int64(i + 1))
	}
	fmt.Printf("Self-test %d scalar (GPU k*G.X vs CPU)...\n", n)
	gpuX, err := gpu.SelfTest(ks)
	if err != nil {
		fmt.Println("Lỗi:", err)
		os.Exit(1)
	}
	bad := 0
	for i, k := range ks {
		cpu := curve.ScalarMult(k, curve.BaseG())
		if cpu.X.Cmp(gpuX[i]) != 0 {
			if bad < 5 {
				fmt.Printf("  LỆCH k=%d\n   CPU=%064x\n   GPU=%064x\n", k, cpu.X, gpuX[i])
			}
			bad++
		}
	}
	if bad == 0 {
		fmt.Printf("OK: %d/%d khớp — field & point GPU đúng.\n", n, n)
	} else {
		fmt.Printf("FAIL: %d/%d lệch — kernel còn bug, chưa dùng để dò được.\n", bad, n)
		os.Exit(1)
	}
}
