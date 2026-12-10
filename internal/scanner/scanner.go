// Package scanner chứa cơ chế lõi để DÒ private key (giống trang "Patoshi Paper").
//
// init() đọc target.json một lần và build sẵn tập mục tiêu `targets` (map toạ độ X
// -> index ví), key map bằng 32 byte big-endian để so khớp nhanh, không qua hex.
//
// Check() quét MỘT dải key liên tiếp bằng cộng điểm tuần tự (P += G) + Montgomery
// batch inversion (1 phép nghịch đảo cho cả lô 1024 điểm) — rẻ hơn ~200 lần so với
// nhân vô hướng lại từng key. main() bốc điểm xuất phát ngẫu nhiên cho mỗi worker.
package scanner

import (
	"encoding/json"
	"fmt"
	"math/big"
	"os"
	"strings"
	"sync/atomic"

	"go-21953-btc/internal/curve"
)

// BatchSize: số điểm gom lại trước mỗi lần batch-invert (1 ModInverse cho cả lô).
const BatchSize = 1024

// TargetFile là đường dẫn file input mà init() đọc.
var TargetFile = "target.json"

// BTCWallet là một ví cần dò.
type BTCWallet struct {
	Address  string // địa chỉ ví
	X        string // toạ độ X của public key (hex)
	PKScript string
}

// Found là một lần khớp: index của ví trong Wallets + private key tìm được.
type Found struct {
	Index int
	Key   *big.Int
}

// Dữ liệu được init() build sẵn từ target.json:
var (
	Wallets []BTCWallet    // danh sách ví (theo đúng thứ tự trong target.json)
	InitErr error          // lỗi lúc nạp target.json (nil nếu ổn)
	targets map[string]int // X dạng 32 byte big-endian (string) -> index ví
)

type walletJSON struct {
	Address  string `json:"address"`
	X        string `json:"x"`
	PKScript string `json:"pkscript"`
}

type targetFileJSON struct {
	Wallets []walletJSON `json:"wallets"`
}

func init() {
	raw, err := os.ReadFile(TargetFile)
	if err != nil {
		InitErr = fmt.Errorf("không đọc được %s (chạy `go run ./cmd/gen` trước?): %w", TargetFile, err)
		return
	}
	var tf targetFileJSON
	if err := json.Unmarshal(raw, &tf); err != nil {
		InitErr = fmt.Errorf("%s hỏng: %w", TargetFile, err)
		return
	}

	Wallets = make([]BTCWallet, len(tf.Wallets))
	targets = make(map[string]int, len(tf.Wallets))
	var buf [32]byte
	for i, w := range tf.Wallets {
		Wallets[i] = BTCWallet{Address: w.Address, X: w.X, PKScript: w.PKScript}
		bx, ok := new(big.Int).SetString(trim0x(w.X), 16)
		if !ok {
			InitErr = fmt.Errorf("ví %q có toạ độ X không hợp lệ: %q", w.Address, w.X)
			return
		}
		bx.FillBytes(buf[:])
		targets[string(buf[:])] = i
	}
}

// Check quét dải startKey, startKey+1, startKey+2, ... KHÔNG giới hạn số bước, dùng
// cộng điểm tuần tự + batch inversion, so X với tập mục tiêu, cho tới khi:
//   - tìm thấy MỘT khớp (tự set stop=1 rồi trả về), hoặc
//   - main ra hiệu dừng qua stop (một worker khác đã khớp).
//
// Đây là công việc của MỘT worker. main() bốc startKey ngẫu nhiên cho từng worker.
//
//   - stop  (atomic, có thể nil): cờ dừng chung.
//   - tried (atomic, có thể nil): cộng dồn số key đã thử để main hiển thị tiến độ.
func Check(startKey *big.Int, stop *int32, tried *int64) []Found {
	if len(targets) == 0 {
		return nil
	}
	var found []Found

	g := curve.BaseG()
	one := big.NewInt(1)
	key := new(big.Int).Set(startKey)
	batchStart := new(big.Int) // key ở đầu lô hiện tại; key_i = batchStart + i
	cur := curve.FromAffine(curve.ScalarMult(key, g))

	batch := make([]curve.JPoint, 0, BatchSize)
	var buf [32]byte

	flush := func() {
		xs := curve.BatchToAffineX(batch)
		for i, x := range xs {
			if x == nil {
				continue
			}
			x.FillBytes(buf[:])
			if idx, ok := targets[string(buf[:])]; ok {
				k := new(big.Int).Add(batchStart, big.NewInt(int64(i)))
				found = append(found, Found{Index: idx, Key: k})
			}
		}
		if tried != nil {
			atomic.AddInt64(tried, int64(len(xs)))
		}
		batch = batch[:0]
	}

	for {
		if stop != nil && atomic.LoadInt32(stop) == 1 {
			break
		}
		if len(batch) == 0 {
			batchStart.Set(key)
		}
		batch = append(batch, cur)

		cur = cur.AddAffine(g.X, g.Y) // P = P + G (mixed addition)
		key.Add(key, one)

		if len(batch) == BatchSize {
			flush()
			if len(found) > 0 {
				if stop != nil {
					atomic.StoreInt32(stop, 1)
				}
				break
			}
		}
	}
	if len(batch) > 0 {
		flush()
		if len(found) > 0 && stop != nil {
			atomic.StoreInt32(stop, 1)
		}
	}
	return found
}

func trim0x(s string) string {
	s = strings.TrimSpace(s)
	return strings.TrimPrefix(strings.TrimPrefix(s, "0x"), "0X")
}
