// Package btcaddr chuyển một public key secp256k1 thành địa chỉ Bitcoin dạng P2PK/P2PKH
// kiểu cũ (giống các địa chỉ "1..." đời 2009 mà trang Patoshi nhắm tới).
package btcaddr

import (
	"crypto/sha256"
	"math/big"

	"golang.org/x/crypto/ripemd160"
)

const b58Alphabet = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"

// UncompressedPubKey trả về 65 byte dạng 0x04 || X || Y, đúng định dạng public key
// không nén mà các coinbase output năm 2009 dùng.
func UncompressedPubKey(x, y *big.Int) []byte {
	out := make([]byte, 65)
	out[0] = 0x04
	x.FillBytes(out[1:33])
	y.FillBytes(out[33:65])
	return out
}

// Hash160 = RIPEMD160(SHA256(data)) — bước nằm giữa public key và địa chỉ.
func Hash160(data []byte) []byte {
	sh := sha256.Sum256(data)
	r := ripemd160.New()
	r.Write(sh[:])
	return r.Sum(nil)
}

// PKScriptP2PK dựng script dạng "pay-to-pubkey" giống các coinbase output 2009:
//
//	0x41 (đẩy 65 byte) || 0x04||X||Y (public key không nén) || 0xac (OP_CHECKSIG)
//
// Đây đúng là định dạng xuất hiện trong trường "pkscript" của dữ liệu blockchain
// (ví dụ output coinbase block 3 mà mày dán trước đó).
func PKScriptP2PK(pubKey []byte) []byte {
	out := make([]byte, 0, len(pubKey)+2)
	out = append(out, byte(len(pubKey))) // 0x41 = 65 khi pubKey không nén
	out = append(out, pubKey...)
	out = append(out, 0xac) // OP_CHECKSIG
	return out
}

// AddressFromPubKey tạo địa chỉ Base58Check dạng "1..." (mainnet, version byte 0x00)
// từ public key không nén.
func AddressFromPubKey(pubKey []byte) string {
	h160 := Hash160(pubKey)
	payload := append([]byte{0x00}, h160...)
	checksum := doubleSHA256(payload)[:4]
	full := append(payload, checksum...)
	return base58Encode(full)
}

func doubleSHA256(b []byte) []byte {
	h1 := sha256.Sum256(b)
	h2 := sha256.Sum256(h1[:])
	return h2[:]
}

func base58Encode(input []byte) string {
	x := new(big.Int).SetBytes(input)
	zero := big.NewInt(0)
	base := big.NewInt(58)
	mod := new(big.Int)
	var out []byte
	for x.Cmp(zero) > 0 {
		x.DivMod(x, base, mod)
		out = append(out, b58Alphabet[mod.Int64()])
	}
	// đảo ngược
	for i, j := 0, len(out)-1; i < j; i, j = i+1, j-1 {
		out[i], out[j] = out[j], out[i]
	}
	// giữ số 0 đầu (mỗi byte 0x00 ở đầu input -> ký tự '1')
	for _, b := range input {
		if b == 0x00 {
			out = append([]byte{'1'}, out...)
		} else {
			break
		}
	}
	return string(out)
}
