// Package curve cài đặt tối giản đường cong secp256k1 (dùng trong Bitcoin),
// đủ để minh hoạ đúng cơ chế mà trang "Patoshi Paper" mô tả:
//
//  1. Mỗi public key là kết quả phép nhân điểm k·G (k = private key, G = điểm gốc cố định).
//  2. Quét tuần tự được làm bằng phép CỘNG điểm (P = P + G) thay vì nhân lại từ đầu mỗi lần,
//     vì cộng điểm rẻ hơn rất nhiều.
//  3. Muốn lấy toạ độ X (affine) từ toạ độ Jacobian cần một phép nghịch đảo modulo (chia),
//     vốn chậm. "Montgomery's batch inversion trick" gom N điểm lại, chỉ làm 1 phép nghịch
//     đảo chung cho cả lô thay vì N phép riêng lẻ — đúng thứ trang web đó dùng.
//
// Đây là bản giáo dục, không tối ưu để dùng trong sản phẩm thật.
package curve

import "math/big"

// Tham số chuẩn của secp256k1.
var (
	P  = mustHex("FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEFFFFFC2F")
	N  = mustHex("FFFFFFFFFFFFFFFFFFFFFFFFFFFFFFFEBAAEDCE6AF48A03BBFD25E8CD0364141")
	Gx = mustHex("79BE667EF9DCBBAC55A06295CE870B07029BFCDB2DCE28D959F2815B16F81798")
	Gy = mustHex("483ADA7726A3C4655DA4FBFC0E1108A8FD17B448A68554199C47D08FFB10D4B8")
)

func mustHex(s string) *big.Int {
	n, ok := new(big.Int).SetString(s, 16)
	if !ok {
		panic("bad hex constant: " + s)
	}
	return n
}

// Point là một điểm affine (X, Y) trên đường cong. Infinity biểu diễn điểm tại vô cực.
type Point struct {
	X, Y     *big.Int
	Infinity bool
}

// JPoint là điểm ở toạ độ Jacobian (X, Y, Z), liên hệ với affine qua:
//
//	x_affine = X / Z^2
//	y_affine = Y / Z^3
//
// Cộng/nhân đôi ở Jacobian không cần phép chia nên nhanh hơn nhiều so với affine.
type JPoint struct {
	X, Y, Z *big.Int
}

func modP(x *big.Int) *big.Int { return new(big.Int).Mod(x, P) }

// FromAffine chuyển một điểm affine sang Jacobian (Z = 1).
func FromAffine(p Point) JPoint {
	if p.Infinity {
		return JPoint{big.NewInt(1), big.NewInt(1), big.NewInt(0)}
	}
	return JPoint{new(big.Int).Set(p.X), new(big.Int).Set(p.Y), big.NewInt(1)}
}

// IsInfinity báo điểm Jacobian có phải là điểm tại vô cực không (Z == 0).
func (j JPoint) IsInfinity() bool { return j.Z.Sign() == 0 }

// Double tính 2*J (nhân đôi điểm) theo công thức Jacobian chuẩn cho đường cong a=0 (như secp256k1).
func (j JPoint) Double() JPoint {
	if j.IsInfinity() || j.Y.Sign() == 0 {
		return JPoint{big.NewInt(1), big.NewInt(1), big.NewInt(0)}
	}
	ySq := modP(new(big.Int).Mul(j.Y, j.Y))
	s := modP(new(big.Int).Mul(big.NewInt(4), new(big.Int).Mul(j.X, ySq)))
	ySqSq := modP(new(big.Int).Mul(ySq, ySq))
	m := modP(new(big.Int).Mul(big.NewInt(3), new(big.Int).Mul(j.X, j.X)))
	x3 := modP(new(big.Int).Sub(new(big.Int).Mul(m, m), new(big.Int).Mul(big.NewInt(2), s)))
	y3 := modP(new(big.Int).Sub(new(big.Int).Mul(m, new(big.Int).Sub(s, x3)), new(big.Int).Mul(big.NewInt(8), ySqSq)))
	z3 := modP(new(big.Int).Mul(big.NewInt(2), new(big.Int).Mul(j.Y, j.Z)))
	return JPoint{x3, y3, z3}
}

// AddAffine cộng một điểm Jacobian với một điểm AFFINE (Z=1 ngầm định).
// Đây gọi là "mixed addition" — rẻ hơn cộng hai điểm Jacobian đầy đủ, và là
// phép dùng ở mỗi bước quét tuần tự: P_tiếp_theo = P_hiện_tại + G.
func (j JPoint) AddAffine(ax, ay *big.Int) JPoint {
	if j.IsInfinity() {
		return JPoint{new(big.Int).Set(ax), new(big.Int).Set(ay), big.NewInt(1)}
	}
	z1z1 := modP(new(big.Int).Mul(j.Z, j.Z))
	u2 := modP(new(big.Int).Mul(ax, z1z1))
	s2 := modP(new(big.Int).Mul(ay, new(big.Int).Mul(j.Z, z1z1)))
	h := modP(new(big.Int).Sub(u2, j.X))
	r := modP(new(big.Int).Sub(s2, j.Y))
	if h.Sign() == 0 {
		if r.Sign() == 0 {
			return j.Double()
		}
		return JPoint{big.NewInt(1), big.NewInt(1), big.NewInt(0)} // P + (-P) = vô cực
	}
	hh := modP(new(big.Int).Mul(h, h))
	hhh := modP(new(big.Int).Mul(hh, h))
	v := modP(new(big.Int).Mul(j.X, hh))
	x3 := modP(new(big.Int).Sub(new(big.Int).Sub(new(big.Int).Mul(r, r), hhh), new(big.Int).Mul(big.NewInt(2), v)))
	y3 := modP(new(big.Int).Sub(new(big.Int).Mul(r, new(big.Int).Sub(v, x3)), new(big.Int).Mul(j.Y, hhh)))
	z3 := modP(new(big.Int).Mul(j.Z, h))
	return JPoint{x3, y3, z3}
}

// ScalarMult tính k*P bằng double-and-add — dùng để sinh key (một lần, không cần nhanh)
// và để tính điểm bắt đầu của mỗi worker.
func ScalarMult(k *big.Int, p Point) Point {
	result := JPoint{big.NewInt(1), big.NewInt(1), big.NewInt(0)} // vô cực
	base := FromAffine(p)
	kk := new(big.Int).Set(k)
	for kk.Sign() > 0 {
		if kk.Bit(0) == 1 {
			if result.IsInfinity() {
				result = base
			} else if base.Z.Cmp(big.NewInt(1)) == 0 {
				result = result.AddAffine(base.X, base.Y)
			} else {
				result = jacobianAdd(result, base)
			}
		}
		base = base.Double()
		kk.Rsh(kk, 1)
	}
	return toAffineSingle(result)
}

func jacobianAdd(a, b JPoint) JPoint {
	if a.IsInfinity() {
		return b
	}
	if b.IsInfinity() {
		return a
	}
	z1z1 := modP(new(big.Int).Mul(a.Z, a.Z))
	z2z2 := modP(new(big.Int).Mul(b.Z, b.Z))
	u1 := modP(new(big.Int).Mul(a.X, z2z2))
	u2 := modP(new(big.Int).Mul(b.X, z1z1))
	s1 := modP(new(big.Int).Mul(a.Y, new(big.Int).Mul(b.Z, z2z2)))
	s2 := modP(new(big.Int).Mul(b.Y, new(big.Int).Mul(a.Z, z1z1)))
	h := modP(new(big.Int).Sub(u2, u1))
	r := modP(new(big.Int).Sub(s2, s1))
	if h.Sign() == 0 {
		if r.Sign() == 0 {
			return a.Double()
		}
		return JPoint{big.NewInt(1), big.NewInt(1), big.NewInt(0)}
	}
	hh := modP(new(big.Int).Mul(h, h))
	hhh := modP(new(big.Int).Mul(hh, h))
	v := modP(new(big.Int).Mul(u1, hh))
	x3 := modP(new(big.Int).Sub(new(big.Int).Sub(new(big.Int).Mul(r, r), hhh), new(big.Int).Mul(big.NewInt(2), v)))
	y3 := modP(new(big.Int).Sub(new(big.Int).Mul(r, new(big.Int).Sub(v, x3)), new(big.Int).Mul(s1, hhh)))
	z3 := modP(new(big.Int).Mul(new(big.Int).Mul(a.Z, b.Z), h))
	return JPoint{x3, y3, z3}
}

func toAffineSingle(j JPoint) Point {
	if j.IsInfinity() {
		return Point{Infinity: true}
	}
	zInv := new(big.Int).ModInverse(j.Z, P)
	zInv2 := modP(new(big.Int).Mul(zInv, zInv))
	zInv3 := modP(new(big.Int).Mul(zInv2, zInv))
	return Point{X: modP(new(big.Int).Mul(j.X, zInv2)), Y: modP(new(big.Int).Mul(j.Y, zInv3))}
}

// BatchToAffineX là "Montgomery's trick": cho N điểm Jacobian, trả về toạ độ X affine
// của tất cả, nhưng chỉ dùng ĐÚNG MỘT phép nghịch đảo modulo cho cả lô thay vì N phép.
// Đây là tối ưu chính mà trang Patoshi mô tả để tăng tốc so khớp.
func BatchToAffineX(points []JPoint) []*big.Int {
	n := len(points)
	if n == 0 {
		return nil
	}
	// prefix[i] = Z0*Z1*...*Z(i-1), prefix[0] = 1
	prefix := make([]*big.Int, n+1)
	prefix[0] = big.NewInt(1)
	for i := 0; i < n; i++ {
		prefix[i+1] = modP(new(big.Int).Mul(prefix[i], points[i].Z))
	}
	// Một phép nghịch đảo duy nhất cho tích toàn bộ.
	inv := new(big.Int).ModInverse(prefix[n], P)
	if inv == nil {
		inv = big.NewInt(0) // một Z nào đó = 0 (vô cực) — xử lý riêng ở dưới
	}
	xs := make([]*big.Int, n)
	// Lan truyền ngược để tách nghịch đảo riêng cho từng Z.
	for i := n - 1; i >= 0; i-- {
		if points[i].Z.Sign() == 0 {
			xs[i] = nil // điểm vô cực, không có X affine hợp lệ
			continue
		}
		zInv := modP(new(big.Int).Mul(inv, prefix[i]))
		inv = modP(new(big.Int).Mul(inv, points[i].Z))
		zInv2 := modP(new(big.Int).Mul(zInv, zInv))
		xs[i] = modP(new(big.Int).Mul(points[i].X, zInv2))
	}
	return xs
}

// BaseG trả về điểm gốc G của secp256k1 (affine).
func BaseG() Point { return Point{X: Gx, Y: Gy} }
