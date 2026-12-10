// secp256k1.cuh — số học field + điểm EC cho secp256k1, chạy trên device (CUDA).
//
// CẢNH BÁO: đây là bản scaffold, CHƯA được kiểm nghiệm trên phần cứng GPU. Phải
// chạy self-test (so với bản CPU trong internal/curve) trước khi tin kết quả.
//
// Field element = 4 limb uint64 little-endian (n[0] là limb thấp nhất).
// fe_mul dùng `unsigned __int128` cho tích/đẩy nhớ — cần nvcc hỗ trợ __int128
// device code (CUDA >= 11.5). Nếu nvcc báo lỗi, thay fe_mul bằng bản __umul64hi.
#pragma once
#include <stdint.h>

#define GPU_BATCH 64

typedef struct { uint64_t n[4]; } fe;    // phần tử field mod p
typedef struct { fe X, Y, Z; } gej;      // điểm Jacobian (Z=0 là vô cực)

// p = 2^256 - 2^32 - 977
__device__ __constant__ uint64_t P[4]  = {0xFFFFFFFEFFFFFC2FULL,0xFFFFFFFFFFFFFFFFULL,0xFFFFFFFFFFFFFFFFULL,0xFFFFFFFFFFFFFFFFULL};
// p-2 (số mũ cho nghịch đảo Fermat)
__device__ __constant__ uint64_t PM2[4]= {0xFFFFFFFEFFFFFC2DULL,0xFFFFFFFFFFFFFFFFULL,0xFFFFFFFFFFFFFFFFULL,0xFFFFFFFFFFFFFFFFULL};
// G (điểm gốc), limb little-endian
__device__ __constant__ uint64_t GX[4] = {0x59F2815B16F81798ULL,0x029BFCDB2DCE28D9ULL,0x55A06295CE870B07ULL,0x79BE667EF9DCBBACULL};
__device__ __constant__ uint64_t GY[4] = {0x9C47D08FFB10D4B8ULL,0xFD17B448A6855419ULL,0x5DA4FBFC0E1108A8ULL,0x483ADA7726A3C465ULL};

__device__ __forceinline__ void fe_copy(fe* r, const fe* a){ r->n[0]=a->n[0];r->n[1]=a->n[1];r->n[2]=a->n[2];r->n[3]=a->n[3]; }
__device__ __forceinline__ void fe_set_u64(fe* r, uint64_t v){ r->n[0]=v;r->n[1]=0;r->n[2]=0;r->n[3]=0; }
__device__ __forceinline__ int  fe_is_zero(const fe* a){ return (a->n[0]|a->n[1]|a->n[2]|a->n[3])==0; }
__device__ __forceinline__ int  fe_eq(const fe* a, const fe* b){ return a->n[0]==b->n[0]&&a->n[1]==b->n[1]&&a->n[2]==b->n[2]&&a->n[3]==b->n[3]; }

// so a với P: trả -1/0/1
__device__ __forceinline__ int fe_cmp_p(const fe* a){
  for(int i=3;i>=0;i--){ if(a->n[i]<P[i]) return -1; if(a->n[i]>P[i]) return 1; }
  return 0;
}
// nếu a >= p thì a -= p (gọi tối đa 2 lần để chuẩn hoá)
__device__ __forceinline__ void fe_reduce_once(fe* a){
  if(fe_cmp_p(a) >= 0){
    unsigned __int128 borrow=0;
    for(int i=0;i<4;i++){ unsigned __int128 cur=(unsigned __int128)a->n[i]-P[i]-borrow; a->n[i]=(uint64_t)cur; borrow=(cur>>64)&1; }
  }
}
__device__ __forceinline__ void fe_add(fe* r, const fe* a, const fe* b){
  unsigned __int128 c=0;
  for(int i=0;i<4;i++){ unsigned __int128 cur=(unsigned __int128)a->n[i]+b->n[i]+c; r->n[i]=(uint64_t)cur; c=cur>>64; }
  // nếu tràn 2^256, fold +C (2^256 ≡ 0x1000003D1)
  if(c){ unsigned __int128 cc=(unsigned __int128)0x1000003D1ULL; for(int i=0;i<4&&cc;i++){ unsigned __int128 cur=(unsigned __int128)r->n[i]+(uint64_t)cc; r->n[i]=(uint64_t)cur; cc=(cur>>64)+(cc>>64);} }
  fe_reduce_once(r); fe_reduce_once(r);
}
__device__ __forceinline__ void fe_add_u64(fe* r, const fe* a, uint64_t v){
  unsigned __int128 cur=(unsigned __int128)a->n[0]+v; r->n[0]=(uint64_t)cur; unsigned __int128 c=cur>>64;
  cur=(unsigned __int128)a->n[1]+c; r->n[1]=(uint64_t)cur; c=cur>>64;
  cur=(unsigned __int128)a->n[2]+c; r->n[2]=(uint64_t)cur; c=cur>>64;
  cur=(unsigned __int128)a->n[3]+c; r->n[3]=(uint64_t)cur;
  fe_reduce_once(r);
}
// r = a - b (mod p)
__device__ __forceinline__ void fe_sub(fe* r, const fe* a, const fe* b){
  unsigned __int128 borrow=0; uint64_t t[4];
  for(int i=0;i<4;i++){ unsigned __int128 cur=(unsigned __int128)a->n[i]-b->n[i]-borrow; t[i]=(uint64_t)cur; borrow=(cur>>64)&1; }
  if(borrow){ // + p
    unsigned __int128 c=0; for(int i=0;i<4;i++){ unsigned __int128 cur=(unsigned __int128)t[i]+P[i]+c; t[i]=(uint64_t)cur; c=cur>>64; }
  }
  r->n[0]=t[0];r->n[1]=t[1];r->n[2]=t[2];r->n[3]=t[3];
}
// reduce 8-limb t mod p (2^256 ≡ 0x1000003D1)
__device__ __forceinline__ void fe_reduce512(fe* r, uint64_t t[8]){
  const unsigned __int128 C=0x1000003D1ULL;
  while(t[4]|t[5]|t[6]|t[7]){
    uint64_t hi[4]={t[4],t[5],t[6],t[7]}; t[4]=t[5]=t[6]=t[7]=0;
    unsigned __int128 carry=0;
    for(int i=0;i<4;i++){ unsigned __int128 cur=(unsigned __int128)hi[i]*C + t[i] + carry; t[i]=(uint64_t)cur; carry=cur>>64; }
    int idx=4; unsigned __int128 cc=carry;
    while(cc && idx<8){ unsigned __int128 cur=(unsigned __int128)t[idx]+cc; t[idx]=(uint64_t)cur; cc=cur>>64; idx++; }
  }
  r->n[0]=t[0];r->n[1]=t[1];r->n[2]=t[2];r->n[3]=t[3];
  fe_reduce_once(r); fe_reduce_once(r);
}
__device__ __forceinline__ void fe_mul(fe* r, const fe* a, const fe* b){
  uint64_t t[8]={0,0,0,0,0,0,0,0};
  for(int i=0;i<4;i++){
    unsigned __int128 carry=0;
    for(int j=0;j<4;j++){
      unsigned __int128 cur=(unsigned __int128)a->n[i]*b->n[j] + t[i+j] + carry;
      t[i+j]=(uint64_t)cur; carry=cur>>64;
    }
    t[i+4]=(uint64_t)carry;
  }
  fe_reduce512(r,t);
}
__device__ __forceinline__ void fe_sqr(fe* r, const fe* a){ fe_mul(r,a,a); }

// nghịch đảo modulo bằng Fermat: a^(p-2). Chậm nhưng đúng; dùng cho batch inversion.
__device__ void fe_inv(fe* r, const fe* a){
  fe res; fe_set_u64(&res,1);
  for(int bit=255; bit>=0; bit--){
    fe_sqr(&res,&res);
    if((PM2[bit>>6]>>(bit&63))&1ULL){ fe_mul(&res,&res,a); }
  }
  fe_copy(r,&res);
}

__device__ __forceinline__ void gej_set_infinity(gej* r){ fe_set_u64(&r->X,1); fe_set_u64(&r->Y,1); fe_set_u64(&r->Z,0); }
__device__ __forceinline__ int  gej_is_infinity(const gej* a){ return fe_is_zero(&a->Z); }
__device__ __forceinline__ void fe_mul2(fe* r, const fe* a){ fe_add(r,a,a); }
__device__ __forceinline__ void fe_mul3(fe* r, const fe* a){ fe t; fe_add(&t,a,a); fe_add(r,&t,a); }

// nhân đôi điểm Jacobian (a=0)
__device__ void gej_double(gej* r, const gej* p){
  if(gej_is_infinity(p) || fe_is_zero(&p->Y)){ gej_set_infinity(r); return; }
  fe ysq, s, ysqsq, m, x3, y3, z3, t, t2;
  fe_sqr(&ysq,&p->Y);
  fe_mul(&t,&p->X,&ysq); fe_mul2(&t2,&t); fe_mul2(&s,&t2);        // s = 4*X*Y^2
  fe_sqr(&ysqsq,&ysq);                                            // Y^4
  fe_sqr(&t,&p->X); fe_mul3(&m,&t);                               // m = 3*X^2
  fe_sqr(&t,&m); fe_mul2(&t2,&s); fe_sub(&x3,&t,&t2);             // x3 = m^2 - 2s
  fe_sub(&t,&s,&x3); fe_mul(&t,&m,&t);                            // m*(s-x3)
  fe_mul2(&t2,&ysqsq); fe_mul2(&t2,&t2); fe_mul2(&t2,&t2);        // 8*Y^4
  fe_sub(&y3,&t,&t2);
  fe_mul(&t,&p->Y,&p->Z); fe_mul2(&z3,&t);                        // z3 = 2*Y*Z
  r->X=x3; r->Y=y3; r->Z=z3;
}
// cộng điểm Jacobian + điểm affine (ax,ay) — mixed addition
__device__ void gej_add_affine(gej* r, const gej* p, const fe* ax, const fe* ay){
  if(gej_is_infinity(p)){ fe_copy(&r->X,ax); fe_copy(&r->Y,ay); fe_set_u64(&r->Z,1); return; }
  fe z1z1,u2,s2,h,rr,hh,hhh,v,x3,y3,z3,t,t2;
  fe_sqr(&z1z1,&p->Z);
  fe_mul(&u2,ax,&z1z1);
  fe_mul(&t,&p->Z,&z1z1); fe_mul(&s2,ay,&t);
  fe_sub(&h,&u2,&p->X);
  fe_sub(&rr,&s2,&p->Y);
  if(fe_is_zero(&h)){ if(fe_is_zero(&rr)){ gej_double(r,p); return; } gej_set_infinity(r); return; }
  fe_sqr(&hh,&h); fe_mul(&hhh,&hh,&h); fe_mul(&v,&p->X,&hh);
  fe_sqr(&t,&rr); fe_sub(&t,&t,&hhh); fe_mul2(&t2,&v); fe_sub(&x3,&t,&t2);
  fe_sub(&t,&v,&x3); fe_mul(&t,&rr,&t); fe_mul(&t2,&p->Y,&hhh); fe_sub(&y3,&t,&t2);
  fe_mul(&z3,&p->Z,&h);
  r->X=x3; r->Y=y3; r->Z=z3;
}
// cộng hai điểm Jacobian đầy đủ (dùng trong scalar_mul)
__device__ void gej_add(gej* r, const gej* a, const gej* b){
  if(gej_is_infinity(a)){ *r=*b; return; }
  if(gej_is_infinity(b)){ *r=*a; return; }
  fe z1z1,z2z2,u1,u2,s1,s2,h,rr,hh,hhh,v,x3,y3,z3,t,t2;
  fe_sqr(&z1z1,&a->Z); fe_sqr(&z2z2,&b->Z);
  fe_mul(&u1,&a->X,&z2z2); fe_mul(&u2,&b->X,&z1z1);
  fe_mul(&t,&b->Z,&z2z2); fe_mul(&s1,&a->Y,&t);
  fe_mul(&t,&a->Z,&z1z1); fe_mul(&s2,&b->Y,&t);
  fe_sub(&h,&u2,&u1); fe_sub(&rr,&s2,&s1);
  if(fe_is_zero(&h)){ if(fe_is_zero(&rr)){ gej_double(r,a); return; } gej_set_infinity(r); return; }
  fe_sqr(&hh,&h); fe_mul(&hhh,&hh,&h); fe_mul(&v,&u1,&hh);
  fe_sqr(&t,&rr); fe_sub(&t,&t,&hhh); fe_mul2(&t2,&v); fe_sub(&x3,&t,&t2);
  fe_sub(&t,&v,&x3); fe_mul(&t,&rr,&t); fe_mul(&t2,&s1,&hhh); fe_sub(&y3,&t,&t2);
  fe_mul(&t,&a->Z,&b->Z); fe_mul(&z3,&t,&h);
  r->X=x3; r->Y=y3; r->Z=z3;
}
// k*G bằng double-and-add
__device__ void scalar_mul_G(gej* r, const fe* k){
  gej result, base; gej_set_infinity(&result);
  fe_copy(&base.X,(const fe*)GX); fe_copy(&base.Y,(const fe*)GY); fe_set_u64(&base.Z,1);
  for(int bit=0; bit<256; bit++){
    if((k->n[bit>>6]>>(bit&63))&1ULL){ gej res2; gej_add(&res2,&result,&base); result=res2; }
    gej b2; gej_double(&b2,&base); base=b2;
  }
  *r=result;
}
// toạ độ X affine của 1 điểm Jacobian (1 nghịch đảo)
__device__ void gej_x_affine(fe* x, const gej* p){
  fe zinv, zinv2; fe_inv(&zinv,&p->Z); fe_sqr(&zinv2,&zinv); fe_mul(x,&p->X,&zinv2);
}
