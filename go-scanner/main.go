// go-scanner — port bản Bun CLI sang Go, GIỮ NGUYÊN logic bản browser/Bun:
//
//	base = SHA256(seed) (seed ngẫu nhiên, lưu state để resume như localStorage);
//	N worker (goroutine), worker i khởi động ở base+offset+i, bước nhảy = N (interleave);
//	cửa sổ 256 điểm -> Montgomery batch inversion (1 nghịch đảo/cửa sổ) -> tra map mục tiêu;
//	offset lũy tiến (resume lần sau). Trúng -> kiểm chứng -> ghi found.json -> thoát.
//
// Dùng:
//
//	go run ./go-scanner --targets <file.json> [--cores N] [--reset] [--no-state]
//	                    [--state sat-state.json] [--out found.json]
//
// --targets nhận {"wallets":[{"address","x"}...]} (output `go run ./cmd/gen`)
//
//	hoặc {"xs":["<hex X>", ...], "addrs":["..."]?}
package main

import (
	"crypto/rand"
	"crypto/sha256"
	"encoding/hex"
	"encoding/json"
	"flag"
	"fmt"
	"math/big"
	"os"
	"os/signal"
	"runtime"
	"strings"
	"sync"
	"sync/atomic"
	"syscall"
	"time"

	"go-21953-btc/internal/curve"
)

const Window = 256 // số điểm mỗi cửa sổ (chi phí 1 nghịch đảo chia đều)

type walletJSON struct {
	Address string `json:"address"`
	X       string `json:"x"`
}
type targetsJSON struct {
	Wallets []walletJSON `json:"wallets"`
	Xs      []string     `json:"xs"`
	Addrs   []string     `json:"addrs"`
}
type stateJSON struct {
	Seed   string `json:"seed"`
	Offset uint64 `json:"offset"`
}
type foundJSON struct {
	Key      string `json:"key"`
	X        string `json:"x"`
	Address  string `json:"address"`
	Verified bool   `json:"verified"`
}

func norm(h string) string {
	h = strings.TrimSpace(h)
	h = strings.TrimPrefix(strings.TrimPrefix(h, "0x"), "0X")
	for len(h) < 64 {
		h = "0" + h
	}
	return h
}

func main() {
	targetsPath := flag.String("targets", "", "file mục tiêu (.wallets[] hoặc .xs[])")
	coresF := flag.Int("cores", runtime.NumCPU(), "số worker (goroutine)")
	statePath := flag.String("state", "sat-state.json", "file lưu seed+offset để resume")
	outPath := flag.String("out", "found.json", "file ghi khi trúng")
	reset := flag.Bool("reset", false, "bốc vùng dò mới (seed mới, offset 0)")
	noState := flag.Bool("no-state", false, "không đọc/ghi state (random mỗi lần)")
	flag.Parse()

	if *targetsPath == "" {
		fmt.Println("Thiếu --targets <file.json>")
		os.Exit(1)
	}
	cores := *coresF
	if cores < 1 {
		cores = 1
	}

	// ----- nạp mục tiêu -----
	raw, err := os.ReadFile(*targetsPath)
	if err != nil {
		fmt.Println("không đọc được targets:", err)
		os.Exit(1)
	}
	var tj targetsJSON
	if err := json.Unmarshal(raw, &tj); err != nil {
		fmt.Println("targets.json hỏng:", err)
		os.Exit(1)
	}
	var xsHex []string
	var addrs []string
	if len(tj.Wallets) > 0 {
		for _, w := range tj.Wallets {
			xsHex = append(xsHex, norm(w.X))
			addrs = append(addrs, w.Address)
		}
	} else if len(tj.Xs) > 0 {
		for _, h := range tj.Xs {
			xsHex = append(xsHex, norm(h))
		}
		addrs = tj.Addrs
	} else {
		fmt.Println("targets cần .wallets[] hoặc .xs[]")
		os.Exit(1)
	}

	targetMap := make(map[[32]byte]int, len(xsHex))
	targetBig := make([]*big.Int, len(xsHex))
	for i, h := range xsHex {
		v, ok := new(big.Int).SetString(h, 16)
		if !ok {
			fmt.Printf("toạ độ X #%d không hợp lệ: %q\n", i, h)
			os.Exit(1)
		}
		targetBig[i] = v
		var b [32]byte
		v.FillBytes(b[:])
		targetMap[b] = i
	}

	// ----- seed/offset (resume như localStorage của bản browser) -----
	var seed string
	var offset0 uint64
	switch {
	case *noState:
		seed = randHex16()
	case !*reset && fileExists(*statePath):
		var st stateJSON
		b, _ := os.ReadFile(*statePath)
		if json.Unmarshal(b, &st) == nil && st.Seed != "" {
			seed = st.Seed
			offset0 = st.Offset
		} else {
			seed = randHex16()
		}
	default:
		seed = randHex16()
	}
	// base = SHA256(seed) -> big.Int 256-bit
	sum := sha256.Sum256([]byte(seed))
	base := new(big.Int).SetBytes(sum[:])

	fmt.Printf("Mục tiêu : %d ví | cores: %d | stride: %d\n", len(xsHex), cores, cores)
	fmt.Printf("base     : %064x (seed %s)\n", base, seed)
	if *noState {
		fmt.Printf("offset   : %d (không lưu state)\n", offset0)
	} else {
		fmt.Printf("offset   : %d (resume từ %s)\n", offset0, *statePath)
	}
	fmt.Println("Dò tới khi khớp một ví thì dừng (Ctrl+C để dừng — lần sau chạy tiếp)...")
	fmt.Println()

	// ----- dò song song -----
	g := curve.BaseG()
	strideBig := big.NewInt(int64(cores))
	strideG := curve.ScalarMult(strideBig, g)

	var (
		stop  int32
		tried int64
		mu    sync.Mutex
		fKey  *big.Int
		fIdx  = -1
		wg    sync.WaitGroup
	)

	for i := 0; i < cores; i++ {
		startK := new(big.Int).Add(base, new(big.Int).SetUint64(offset0+uint64(i)))
		wg.Add(1)
		go func(startK *big.Int) {
			defer wg.Done()
			cur := curve.FromAffine(curve.ScalarMult(startK, g))
			curKey := new(big.Int).Set(startK)
			win := make([]curve.JPoint, Window)
			var buf [32]byte
			for atomic.LoadInt32(&stop) == 0 {
				batchStart := new(big.Int).Set(curKey)
				for j := 0; j < Window; j++ {
					win[j] = cur
					cur = cur.AddAffine(strideG.X, strideG.Y)
					curKey.Add(curKey, strideBig)
				}
				xs := curve.BatchToAffineX(win)
				for j, x := range xs {
					if x == nil {
						continue
					}
					x.FillBytes(buf[:])
					if idx, ok := targetMap[buf]; ok {
						key := new(big.Int).Add(batchStart,
							new(big.Int).Mul(big.NewInt(int64(j)), strideBig))
						mu.Lock()
						if fIdx < 0 {
							fIdx = idx
							fKey = key
						}
						mu.Unlock()
						atomic.StoreInt32(&stop, 1)
						return
					}
				}
				atomic.AddInt64(&tried, Window)
			}
		}(startK)
	}

	// offset hiện tại = offset0 + tried
	curOffset := func() uint64 { return offset0 + uint64(atomic.LoadInt64(&tried)) }
	saveState := func() {
		if *noState {
			return
		}
		b, _ := json.Marshal(stateJSON{Seed: seed, Offset: curOffset()})
		_ = os.WriteFile(*statePath, b, 0o644)
	}

	// Ctrl+C: lưu offset rồi thoát.
	sig := make(chan os.Signal, 1)
	signal.Notify(sig, os.Interrupt, syscall.SIGTERM)
	go func() {
		<-sig
		atomic.StoreInt32(&stop, 1)
		saveState()
		fmt.Println("\nDừng. offset đã lưu.")
		os.Exit(0)
	}()

	// in tốc độ + lưu state mỗi giây.
	ticker := time.NewTicker(time.Second)
	tickDone := make(chan struct{})
	go func() {
		lastT := time.Now()
		lastO := curOffset()
		for {
			select {
			case <-ticker.C:
				o := curOffset()
				dt := time.Since(lastT).Seconds()
				rate := 0.0
				if dt > 0 {
					rate = float64(o-lastO) / dt
				}
				lastT = time.Now()
				lastO = o
				fmt.Printf("\rĐã dò %s key, %s key/s, %d worker   ",
					grp(o), grp(uint64(rate)), cores)
				saveState()
			case <-tickDone:
				return
			}
		}
	}()

	wg.Wait()
	ticker.Stop()
	close(tickDone)

	if fIdx < 0 {
		fmt.Println("\nDừng, chưa khớp ví nào.")
		return
	}

	// ----- kiểm chứng + ghi -----
	pub := curve.ScalarMult(fKey, g)
	gotX := fmt.Sprintf("%064x", pub.X)
	wantX := xsHex[fIdx]
	verified := gotX == wantX
	addr := ""
	if fIdx < len(addrs) {
		addr = addrs[fIdx]
	}
	rec := foundJSON{Key: fmt.Sprintf("%064x", fKey), X: wantX, Address: addr, Verified: verified}
	b, _ := json.MarshalIndent(rec, "", "  ")
	_ = os.WriteFile(*outPath, b, 0o644)
	saveState()

	status := "KHỚP"
	if !verified {
		status = "KHÔNG khớp (lỗi logic)"
	}
	fmt.Println("\n=== TRÚNG ===")
	fmt.Println("  ví         :", ifEmpty(addr, "(không rõ địa chỉ)"))
	fmt.Println("  private key:", rec.Key)
	fmt.Println("  verify     :", status)
	fmt.Println("  đã lưu     :", *outPath)
}

func randHex16() string {
	var b [16]byte
	_, _ = rand.Read(b[:])
	return hex.EncodeToString(b[:])
}
func fileExists(p string) bool { _, err := os.Stat(p); return err == nil }
func ifEmpty(s, d string) string {
	if s == "" {
		return d
	}
	return s
}

// grp định dạng số có dấu chấm ngăn nghìn (kiểu vi-VN).
func grp(n uint64) string {
	s := fmt.Sprintf("%d", n)
	var out []byte
	for i, c := range []byte(s) {
		if i > 0 && (len(s)-i)%3 == 0 {
			out = append(out, '.')
		}
		out = append(out, c)
	}
	return string(out)
}
