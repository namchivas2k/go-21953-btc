// ec.ts — secp256k1 bằng BigInt, PORT NGUYÊN từ bản browser (đã pass test vector
// 1G/2G/3G/5G). Toạ độ Jacobian [X,Y,Z].
export const P = (1n << 256n) - (1n << 32n) - 977n;
export const GX = 0x79BE667EF9DCBBAC55A06295CE870B07029BFCDB2DCE28D959F2815B16F81798n;
export const GY = 0x483ADA7726A3C4655DA4FBFC0E1108A8FD17B448A68554199C47D08FFB10D4B8n;

export const md = (x: bigint): bigint => ((x % P) + P) % P;

export type J = [bigint, bigint, bigint];

export function jdbl(X1: bigint, Y1: bigint, Z1: bigint): J {
  if (Z1 === 0n || Y1 === 0n) return [0n, 1n, 0n];
  const A = md(X1 * X1), B = md(Y1 * Y1), C = md(B * B);
  let D = md(X1 + B); D = md(D * D - A - C); D = md(D + D);
  const E = md(3n * A), F = md(E * E), X3 = md(F - 2n * D);
  return [X3, md(E * (D - X3) - 8n * C), md(2n * Y1 * Z1)];
}

// Cộng điểm Jacobian + điểm affine (X2,Y2): mixed addition.
export function jaddA(X1: bigint, Y1: bigint, Z1: bigint, X2: bigint, Y2: bigint): J {
  if (Z1 === 0n) return [X2, Y2, 1n];
  const Z1Z1 = md(Z1 * Z1), U2 = md(X2 * Z1Z1), S2 = md(Y2 * Z1 * Z1Z1), H = md(U2 - X1);
  if (H === 0n) return md(S2 - Y1) === 0n ? jdbl(X1, Y1, Z1) : [0n, 1n, 0n];
  const HH = md(H * H), I = md(4n * HH), Jc = md(H * I), r = md(2n * (S2 - Y1)), V = md(X1 * I);
  const X3 = md(r * r - Jc - 2n * V);
  return [X3, md(r * (V - X3) - 2n * Y1 * Jc), md((Z1 + H) * (Z1 + H) - Z1Z1 - HH)];
}

// k*G bằng double-and-add.
export function mul(k: bigint): J {
  let R: J = [0n, 1n, 0n];
  for (let i = 255; i >= 0; i--) {
    R = jdbl(R[0], R[1], R[2]);
    if ((k >> BigInt(i)) & 1n) R = jaddA(R[0], R[1], R[2], GX, GY);
  }
  return R;
}

// Nghịch đảo modulo bằng Fermat (a^(p-2)).
export function inv(a: bigint): bigint {
  let r = 1n, b = md(a), e = P - 2n;
  while (e > 0n) { if (e & 1n) r = r * b % P; b = b * b % P; e >>= 1n; }
  return r;
}

export function affine(R: J): [bigint, bigint] {
  const zi = inv(R[2]), z2 = zi * zi % P;
  return [R[0] * z2 % P, R[1] * z2 % P * zi % P];
}
export const affX = (R: J): bigint => affine(R)[0];

export const toHex64 = (x: bigint): string => x.toString(16).padStart(64, "0");
export const fromHex = (h: string): bigint => BigInt("0x" + h.replace(/^0x/i, ""));
