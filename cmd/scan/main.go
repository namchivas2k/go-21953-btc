// scan dò ví: mỗi worker BỐC MỘT điểm xuất phát NGẪU NHIÊN rồi QUÉT TUẦN TỰ từ đó
// (P += G, batch inversion) tới khi KHỚP một ví thì dừng.
//
// scanner.Check() lo việc quét một dải. main() lo PHÂN BỔ SONG SONG:
//   - NumWorkers = số core; mỗi worker bốc start ngẫu nhiên riêng rồi gọi Check();
//   - khớp phát nào thì ghi NGAY vào ExitFile rồi ra hiệu cho mọi worker dừng.
package main

import (
	"crypto/rand"
	"fmt"
	"math/big"
	"os"
	"runtime"
	"sync"
	"sync/atomic"
	"time"

	"go-21953-btc/internal/btcaddr"
	"go-21953-btc/internal/curve"
	"go-21953-btc/internal/scanner"
)

// ExitFile: nơi lưu NGAY ví tìm được (address<TAB>private_key<TAB>verify).
const ExitFile = "exit.txt"

func main() {
	if scanner.InitErr != nil {
		fmt.Println(scanner.InitErr)
		os.Exit(1)
	}
	if len(scanner.Wallets) == 0 {
		fmt.Println("target.json không có ví nào.")
		os.Exit(1)
	}
	wallets := scanner.Wallets

	// Số worker = số core: tác vụ CPU-bound, nhiều hơn chỉ thêm tranh chấp.
	numWorkers := runtime.NumCPU()
	nMinus1 := new(big.Int).Sub(curve.N, big.NewInt(1))

	fmt.Printf("Mục tiêu    : %d ví\n", len(wallets))
	fmt.Printf("Goroutines  : %d (mỗi worker bốc start ngẫu nhiên rồi quét tuần tự + batch inversion)\n", numWorkers)
	fmt.Println("Batch       :", scanner.BatchSize)
	fmt.Println("Ghi kết quả :", ExitFile)
	fmt.Println("Dò tới khi khớp một ví thì dừng (Ctrl+C để huỷ)...")
	fmt.Println()

	var (
		stop     int32
		tried    int64
		mu       sync.Mutex
		foundKey *big.Int
		foundIdx = -1
		wg       sync.WaitGroup
	)

	startedAt := time.Now()

	ticker := time.NewTicker(500 * time.Millisecond)
	tickDone := make(chan struct{})
	go func() {
		for {
			select {
			case <-ticker.C:
				n := atomic.LoadInt64(&tried)
				el := time.Since(startedAt).Seconds()
				if el < 0.001 {
					el = 0.001
				}
				fmt.Printf("\rĐã dò %d key, %.0f key/s, %d goroutines đang chạy   ",
					n, float64(n)/el, numWorkers)
			case <-tickDone:
				return
			}
		}
	}()

	for w := 0; w < numWorkers; w++ {
		// Mỗi worker một điểm xuất phát ngẫu nhiên riêng.
		r, err := rand.Int(rand.Reader, nMinus1)
		if err != nil {
			panic(err)
		}
		startKey := r.Add(r, big.NewInt(1))

		wg.Add(1)
		go func(sk *big.Int) {
			defer wg.Done()
			found := scanner.Check(sk, &stop, &tried)
			if len(found) == 0 {
				return
			}
			mu.Lock()
			if foundIdx < 0 {
				foundIdx = found[0].Index
				foundKey = found[0].Key
			}
			mu.Unlock()
		}(startKey)
	}

	wg.Wait()
	ticker.Stop()
	close(tickDone)

	elapsed := time.Since(startedAt)
	fmt.Println()
	if foundIdx < 0 {
		fmt.Printf("Dừng, chưa khớp ví nào sau %s, %d key đã thử.\n",
			elapsed, atomic.LoadInt64(&tried))
		return
	}

	w := wallets[foundIdx]
	pub := curve.ScalarMult(foundKey, curve.BaseG())
	gotAddr := btcaddr.AddressFromPubKey(btcaddr.UncompressedPubKey(pub.X, pub.Y))
	verified := gotAddr == w.Address

	if f, err := os.Create(ExitFile); err == nil {
		s := "ok"
		if !verified {
			s = "VERIFY-FAIL"
		}
		fmt.Fprintf(f, "%s\t%s\t%s\n", w.Address, foundKey.Text(16), s)
		f.Sync()
		f.Close()
	} else {
		fmt.Printf("Không mở được %s: %v\n", ExitFile, err)
	}

	status := "KHỚP"
	if !verified {
		status = "KHÔNG khớp (lỗi logic)"
	}
	fmt.Printf("=== KHỚP ví sau %s (%d key đã thử) ===\n", elapsed, atomic.LoadInt64(&tried))
	fmt.Printf("  %s\n  private key = %s  (verify: %s)\n", w.Address, foundKey.Text(16), status)
	fmt.Printf("\nĐã lưu vào %s\n", ExitFile)
}
