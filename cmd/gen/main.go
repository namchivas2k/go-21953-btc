// gen tạo 10 cặp key Bitcoin MỚI, HOÀN TOÀN TỰ SINH (không liên quan tới bất kỳ
// địa chỉ thật nào trên blockchain), rồi ghi:
//
//   - secret/private_key.txt : 10 private key thật (CHỈ để đối chiếu, scanner KHÔNG đọc)
//   - target.json             : mảng 10 ví (địa chỉ + X + pkscript)
//
// Private key mỗi ví là NGẪU NHIÊN trên toàn dải [1, N-1], giống một ví thật bất kỳ.
package main

import (
	"crypto/rand"
	"encoding/hex"
	"encoding/json"
	"fmt"
	"math/big"
	"os"
	"strings"

	"go-21953-btc/internal/btcaddr"
	"go-21953-btc/internal/curve"
)

// NumWallets: số ví demo sinh ra.
const NumWallets = 10

type Wallet struct {
	Address  string `json:"address"`
	X        string `json:"x"`
	PKScript string `json:"pkscript"`
	Value    int64  `json:"value"`
	Spent    bool   `json:"spent"`
}

type Target struct {
	Wallets []Wallet `json:"wallets"`
}

func main() {
	nMinus1 := new(big.Int).Sub(curve.N, big.NewInt(1))

	wallets := make([]Wallet, NumWallets)
	var secretLines []string

	for i := 0; i < NumWallets; i++ {
		r, err := rand.Int(rand.Reader, nMinus1)
		if err != nil {
			panic(err)
		}
		priv := r.Add(r, big.NewInt(1))

		pub := curve.ScalarMult(priv, curve.BaseG())
		pubBytes := btcaddr.UncompressedPubKey(pub.X, pub.Y)
		address := btcaddr.AddressFromPubKey(pubBytes)
		pkscript := btcaddr.PKScriptP2PK(pubBytes)

		wallets[i] = Wallet{
			Address:  address,
			X:        fmt.Sprintf("%064x", pub.X),
			PKScript: hex.EncodeToString(pkscript),
			Value:    5_000_000_000,
			Spent:    false,
		}
		secretLines = append(secretLines, fmt.Sprintf("%s  %s", priv.Text(16), address))
	}

	if err := os.MkdirAll("secret", 0o755); err != nil {
		panic(err)
	}
	if err := os.WriteFile("secret/private_key.txt", []byte(strings.Join(secretLines, "\n")+"\n"), 0o600); err != nil {
		panic(err)
	}

	f, err := os.Create("target.json")
	if err != nil {
		panic(err)
	}
	defer f.Close()
	enc := json.NewEncoder(f)
	enc.SetIndent("", "  ")
	if err := enc.Encode(Target{Wallets: wallets}); err != nil {
		panic(err)
	}

	fmt.Printf("Đã tạo %d ví demo (private key ngẫu nhiên toàn dải):\n", NumWallets)
	for i, w := range wallets {
		fmt.Printf("  [%2d] %s\n", i+1, w.Address)
	}
	fmt.Println()
	fmt.Println("  Private key : đã lưu riêng ở secret/private_key.txt (scanner KHÔNG đọc)")
	fmt.Println()
	fmt.Println("Chạy tiếp: go run ./cmd/scan")
}
