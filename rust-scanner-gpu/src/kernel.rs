// kernel.rs — mã nguồn CUDA C (biên dịch runtime bằng nvrtc). Port field/point từ
// bản CPU đã validate; thêm GLV (β/λ) và binary-search trên tập mục tiêu đã sắp xếp.
//
// CHƯA chạy trên GPU ở môi trường dev -> bắt buộc `--selftest` trên máy có GPU.
// Dùng `unsigned __int128` -> cần nvrtc CUDA >= 12 (có hỗ trợ).
pub const KERNEL_SRC: &str = r#"
typedef unsigned long long u64;
typedef unsigned int u32;

// ----- hằng secp256k1 (limb little-endian) -----
__device__ const u64 P[4]   = {0xFFFFFFFEFFFFFC2FULL,0xFFFFFFFFFFFFFFFFULL,0xFFFFFFFFFFFFFFFFULL,0xFFFFFFFFFFFFFFFFULL};
__device__ const u64 PM2[4] = {0xFFFFFFFEFFFFFC2DULL,0xFFFFFFFFFFFFFFFFULL,0xFFFFFFFFFFFFFFFFULL,0xFFFFFFFFFFFFFFFFULL};
__device__ const u64 GXc[4] = {0x59F2815B16F81798ULL,0x029BFCDB2DCE28D9ULL,0x55A06295CE870B07ULL,0x79BE667EF9DCBBACULL};
__device__ const u64 GYc[4] = {0x9C47D08FFB10D4B8ULL,0xFD17B448A6855419ULL,0x5DA4FBFC0E1108A8ULL,0x483ADA7726A3C465ULL};
__device__ const u64 BETAc[4]={0xC1396C28719501EEULL,0x9CF0497512F58995ULL,0x6E64479EAC3434E9ULL,0x7AE96A2B657C0710ULL};
__device__ const u64 Nc[4]   ={0xBFD25E8CD0364141ULL,0xBAAEDCE6AF48A03BULL,0xFFFFFFFFFFFFFFFEULL,0xFFFFFFFFFFFFFFFFULL};
__device__ const u64 LAMc[4] ={0xDF02967C1B23BD72ULL,0x122E22EA20816678ULL,0xA5261C028812645AULL,0x5363AD4CC05C30E0ULL};

#define GPU_BATCH 64
typedef struct { u64 n[4]; } fe;
typedef struct { fe x,y,z; } gej;

__device__ __forceinline__ void fe_copy(fe*r,const fe*a){r->n[0]=a->n[0];r->n[1]=a->n[1];r->n[2]=a->n[2];r->n[3]=a->n[3];}
__device__ __forceinline__ void fe_set(fe*r,u64 v){r->n[0]=v;r->n[1]=0;r->n[2]=0;r->n[3]=0;}
__device__ __forceinline__ int fe_zero(const fe*a){return (a->n[0]|a->n[1]|a->n[2]|a->n[3])==0;}
__device__ __forceinline__ int fe_ge_p(const fe*a){for(int i=3;i>=0;i--){if(a->n[i]<P[i])return 0;if(a->n[i]>P[i])return 1;}return 1;}
__device__ __forceinline__ void fe_redp(fe*a){ if(fe_ge_p(a)){ unsigned __int128 br=0; for(int i=0;i<4;i++){unsigned __int128 c=(unsigned __int128)a->n[i]-P[i]-br; a->n[i]=(u64)c; br=(c>>64)&1;} } }
__device__ void fe_add(fe*r,const fe*a,const fe*b){ unsigned __int128 c=0; for(int i=0;i<4;i++){unsigned __int128 cur=(unsigned __int128)a->n[i]+b->n[i]+c; r->n[i]=(u64)cur; c=cur>>64;} if(c){ unsigned __int128 cc=(unsigned __int128)0x1000003D1ULL; for(int i=0;i<4&&cc;i++){unsigned __int128 t=(unsigned __int128)r->n[i]+(u64)cc; r->n[i]=(u64)t; cc=(t>>64)+(cc>>64);} } fe_redp(r); }
__device__ void fe_sub(fe*r,const fe*a,const fe*b){ unsigned __int128 br=0; u64 t[4]; for(int i=0;i<4;i++){unsigned __int128 c=(unsigned __int128)a->n[i]-b->n[i]-br; t[i]=(u64)c; br=(c>>64)&1;} if(br){unsigned __int128 c=0; for(int i=0;i<4;i++){unsigned __int128 cur=(unsigned __int128)t[i]+P[i]+c; t[i]=(u64)cur; c=cur>>64;}} r->n[0]=t[0];r->n[1]=t[1];r->n[2]=t[2];r->n[3]=t[3]; }
__device__ void fe_mul(fe*r,const fe*a,const fe*b){ u64 t[8]={0,0,0,0,0,0,0,0}; for(int i=0;i<4;i++){unsigned __int128 carry=0; for(int j=0;j<4;j++){unsigned __int128 cur=(unsigned __int128)a->n[i]*b->n[j]+t[i+j]+carry; t[i+j]=(u64)cur; carry=cur>>64;} t[i+4]=(u64)carry;} const unsigned __int128 C=0x1000003D1ULL; while(t[4]|t[5]|t[6]|t[7]){u64 hi[4]={t[4],t[5],t[6],t[7]}; t[4]=t[5]=t[6]=t[7]=0; unsigned __int128 carry=0; for(int i=0;i<4;i++){unsigned __int128 cur=(unsigned __int128)hi[i]*C+t[i]+carry; t[i]=(u64)cur; carry=cur>>64;} int idx=4; unsigned __int128 cc=carry; while(cc&&idx<8){unsigned __int128 cur=(unsigned __int128)t[idx]+cc; t[idx]=(u64)cur; cc=cur>>64; idx++;}} r->n[0]=t[0];r->n[1]=t[1];r->n[2]=t[2];r->n[3]=t[3]; fe_redp(r); }
__device__ __forceinline__ void fe_sqr(fe*r,const fe*a){fe_mul(r,a,a);}
__device__ __forceinline__ void fe_sqrn(fe*r,const fe*a,int n){ fe_copy(r,a); for(int i=0;i<n;i++) fe_sqr(r,r); }
// nghịch đảo bằng addition chain chuẩn secp256k1 (~255 sqr + 15 mul), nhanh hơn Fermat
__device__ void fe_inv(fe*r,const fe*a){
  fe x2,x3,x6,x9,x11,x22,x44,x88,x176,x220,x223,t,tmp;
  fe_sqr(&tmp,a); fe_mul(&x2,&tmp,a);
  fe_sqr(&tmp,&x2); fe_mul(&x3,&tmp,a);
  fe_sqrn(&tmp,&x3,3); fe_mul(&x6,&tmp,&x3);
  fe_sqrn(&tmp,&x6,3); fe_mul(&x9,&tmp,&x3);
  fe_sqrn(&tmp,&x9,2); fe_mul(&x11,&tmp,&x2);
  fe_sqrn(&tmp,&x11,11); fe_mul(&x22,&tmp,&x11);
  fe_sqrn(&tmp,&x22,22); fe_mul(&x44,&tmp,&x22);
  fe_sqrn(&tmp,&x44,44); fe_mul(&x88,&tmp,&x44);
  fe_sqrn(&tmp,&x88,88); fe_mul(&x176,&tmp,&x88);
  fe_sqrn(&tmp,&x176,44); fe_mul(&x220,&tmp,&x44);
  fe_sqrn(&tmp,&x220,3); fe_mul(&x223,&tmp,&x3);
  fe_sqrn(&tmp,&x223,23); fe_mul(&t,&tmp,&x22);
  fe_sqrn(&tmp,&t,5); fe_mul(&t,&tmp,a);
  fe_sqrn(&tmp,&t,3); fe_mul(&t,&tmp,&x2);
  fe_sqrn(&tmp,&t,2); fe_mul(r,&tmp,a);
}

__device__ __forceinline__ void gej_inf(gej*r){fe_set(&r->x,1);fe_set(&r->y,1);fe_set(&r->z,0);}
__device__ void gej_dbl(gej*r,const gej*p){ if(fe_zero(&p->z)||fe_zero(&p->y)){gej_inf(r);return;} fe a,b,c,d,e,f,x3,y3,z3,t,t2; fe_sqr(&a,&p->x); fe_sqr(&b,&p->y); fe_sqr(&c,&b); fe_add(&d,&p->x,&b); fe_sqr(&d,&d); fe_sub(&d,&d,&a); fe_sub(&d,&d,&c); fe_add(&d,&d,&d); fe_add(&e,&a,&a); fe_add(&e,&e,&a); fe_sqr(&f,&e); fe_sub(&x3,&f,&d); fe_sub(&x3,&x3,&d); fe t3; fe_sub(&t3,&d,&x3); fe_mul(&t,&e,&t3); fe_add(&t2,&c,&c); fe_add(&t2,&t2,&t2); fe_add(&t2,&t2,&t2); fe_sub(&y3,&t,&t2); fe_mul(&z3,&p->y,&p->z); fe_add(&z3,&z3,&z3); r->x=x3;r->y=y3;r->z=z3; }
__device__ void gej_addA(gej*r,const gej*p,const fe*x2,const fe*y2){ if(fe_zero(&p->z)){fe_copy(&r->x,x2);fe_copy(&r->y,y2);fe_set(&r->z,1);return;} fe z1z1,u2,s2,h,rr,hh,i,j,v,x3,y3,z3,t,t2; fe_sqr(&z1z1,&p->z); fe_mul(&u2,x2,&z1z1); fe_mul(&s2,y2,&p->z); fe_mul(&s2,&s2,&z1z1); fe_sub(&h,&u2,&p->x); fe_sub(&rr,&s2,&p->y); if(fe_zero(&h)){ if(fe_zero(&rr)){gej_dbl(r,p);return;} gej_inf(r);return;} fe_sqr(&hh,&h); fe_add(&i,&hh,&hh); fe_add(&i,&i,&i); fe_mul(&j,&h,&i); fe_add(&rr,&rr,&rr); fe_mul(&v,&p->x,&i); fe_sqr(&x3,&rr); fe_sub(&x3,&x3,&j); fe_sub(&x3,&x3,&v); fe_sub(&x3,&x3,&v); fe_sub(&t,&v,&x3); fe_mul(&t,&rr,&t); fe_mul(&t2,&p->y,&j); fe_add(&t2,&t2,&t2); fe_sub(&y3,&t,&t2); fe_add(&t,&p->z,&h); fe_sqr(&z3,&t); fe_sub(&z3,&z3,&z1z1); fe_sub(&z3,&z3,&hh); r->x=x3;r->y=y3;r->z=z3; }

// k*G (k là 4 limb little-endian)
__device__ void scalar_mul(gej*r,const u64 k[4]){ gej res; gej_inf(&res); fe gx,gy; fe_copy(&gx,(const fe*)GXc); fe_copy(&gy,(const fe*)GYc); for(int i=255;i>=0;i--){ gej d; gej_dbl(&d,&res); res=d; if((k[i>>6]>>(i&63))&1ULL){ gej a; gej_addA(&a,&res,&gx,&gy); res=a; } } *r=res; }
__device__ void affine_x(fe*x,const gej*p){ fe zi,z2; fe_inv(&zi,&p->z); fe_sqr(&z2,&zi); fe_mul(x,&p->x,&z2); }

// ----- u256 scalar (little-endian) cho GLV: λ·k mod n -----
__device__ void u_add64(u64 r[4],const u64 a[4],u64 v){ unsigned __int128 cur=(unsigned __int128)a[0]+v; r[0]=(u64)cur; unsigned __int128 c=cur>>64; cur=(unsigned __int128)a[1]+c; r[1]=(u64)cur; c=cur>>64; cur=(unsigned __int128)a[2]+c; r[2]=(u64)cur; c=cur>>64; cur=(unsigned __int128)a[3]+c; r[3]=(u64)cur; c=cur>>64; (void)c; }
__device__ int u_ge_n(const u64 a[4]){for(int i=3;i>=0;i--){if(a[i]<Nc[i])return 0;if(a[i]>Nc[i])return 1;}return 1;}
__device__ void u_sub_n(u64 r[4],const u64 a[4]){ unsigned __int128 br=0; for(int i=0;i<4;i++){unsigned __int128 c=(unsigned __int128)a[i]-Nc[i]-br; r[i]=(u64)c; br=(c>>64)&1;} }
__device__ int u_add_c(u64 r[4],const u64 a[4],const u64 b[4]){ unsigned __int128 c=0; for(int i=0;i<4;i++){unsigned __int128 cur=(unsigned __int128)a[i]+b[i]+c; r[i]=(u64)cur; c=cur>>64;} return (int)c; }
__device__ void mulmod_n(u64 r[4],const u64 a[4],const u64 b[4]){ u64 res[4]={0,0,0,0}; for(int i=255;i>=0;i--){ u64 d[4]; int c=u_add_c(d,res,res); if(c||u_ge_n(d)){u_sub_n(res,d);} else {res[0]=d[0];res[1]=d[1];res[2]=d[2];res[3]=d[3];} if((b[i>>6]>>(i&63))&1ULL){ u64 s[4]; int c2=u_add_c(s,res,a); if(c2||u_ge_n(s)){u_sub_n(res,s);} else {res[0]=s[0];res[1]=s[1];res[2]=s[2];res[3]=s[3];} } } r[0]=res[0];r[1]=res[1];r[2]=res[2];r[3]=res[3]; }

// binary-search trên mảng targets (n*4 limb, ĐÃ SẮP XẾP tăng dần theo giá trị 256-bit)
__device__ int tfind(const u64*T,int n,const fe*x){ int lo=0,hi=n-1; while(lo<=hi){ int mid=(lo+hi)>>1; const u64*m=&T[mid*4]; int cmp=0; for(int i=3;i>=0;i--){ if(x->n[i]<m[i]){cmp=-1;break;} if(x->n[i]>m[i]){cmp=1;break;} } if(cmp==0) return mid; if(cmp<0) hi=mid-1; else lo=mid+1; } return -1; }

extern "C" __global__ void scan_kernel(const u64* base,int num_threads,u64 steps,
        const u64* T,int n_targets,int* found_flag,u64* found_key,int* found_pos){
  int tid=blockIdx.x*blockDim.x+threadIdx.x; if(tid>=num_threads) return;
  u64 k[4]; k[0]=base[0];k[1]=base[1];k[2]=base[2];k[3]=base[3];
  u_add64(k,k,(u64)tid);
  // stride = num_threads (interleave) -> strideG = num_threads * G
  fe sx,sy;
  u64 stride[4]={(u64)num_threads,0,0,0}; gej sG; scalar_mul(&sG,stride); affine_x(&sx,&sG); { fe zi,z2; fe_inv(&zi,&sG.z); fe_sqr(&z2,&zi); fe_mul(&sy,&sG.y,&z2); fe_mul(&sy,&sy,&zi); }
  gej cur; scalar_mul(&cur,k);
  fe beta; fe_copy(&beta,(const fe*)BETAc);
  u64 kcur[4]; kcur[0]=k[0];kcur[1]=k[1];kcur[2]=k[2];kcur[3]=k[3];
  fe bufx[GPU_BATCH],bufz[GPU_BATCH],prefix[GPU_BATCH+1]; int zero[GPU_BATCH];
  u64 done=0;
  while(done<steps){
    if(*found_flag) return;
    int cnt=0; u64 bstart[4]; bstart[0]=kcur[0];bstart[1]=kcur[1];bstart[2]=kcur[2];bstart[3]=kcur[3];
    while(cnt<GPU_BATCH && done<steps){ fe_copy(&bufx[cnt],&cur.x); if(fe_zero(&cur.z)){fe_set(&bufz[cnt],1);zero[cnt]=1;}else{fe_copy(&bufz[cnt],&cur.z);zero[cnt]=0;} gej np; gej_addA(&np,&cur,&sx,&sy); cur=np; u_add64(kcur,kcur,(u64)num_threads); cnt++; done++; }
    fe_set(&prefix[0],1); for(int i=0;i<cnt;i++) fe_mul(&prefix[i+1],&prefix[i],&bufz[i]);
    fe ia; fe_inv(&ia,&prefix[cnt]);
    for(int i=cnt-1;i>=0;i--){ fe zinv; fe_mul(&zinv,&ia,&prefix[i]); fe_mul(&ia,&ia,&bufz[i]); if(zero[i])continue; fe z2,ax; fe_sqr(&z2,&zinv); fe_mul(&ax,&bufx[i],&z2);
      int pos=tfind(T,n_targets,&ax);
      if(pos>=0){ if(atomicCAS(found_flag,0,1)==0){ u64 kk[4]; u_add64(kk,bstart,(u64)i*(u64)num_threads); found_key[0]=kk[0];found_key[1]=kk[1];found_key[2]=kk[2];found_key[3]=kk[3]; *found_pos=pos; } return; }
      fe bx; fe_mul(&bx,&beta,&ax); int pos2=tfind(T,n_targets,&bx);
      if(pos2>=0){ if(atomicCAS(found_flag,0,1)==0){ u64 kk[4]; u_add64(kk,bstart,(u64)i*(u64)num_threads); u64 kr[4]; if(u_ge_n(kk)) u_sub_n(kr,kk); else {kr[0]=kk[0];kr[1]=kk[1];kr[2]=kk[2];kr[3]=kk[3];} u64 lk[4]; mulmod_n(lk,(const u64*)LAMc,kr); found_key[0]=lk[0];found_key[1]=lk[1];found_key[2]=lk[2];found_key[3]=lk[3]; *found_pos=pos2; } return; }
      fe b2x; fe_mul(&b2x,&beta,&bx); int pos3=tfind(T,n_targets,&b2x);
      if(pos3>=0){ if(atomicCAS(found_flag,0,1)==0){ u64 kk[4]; u_add64(kk,bstart,(u64)i*(u64)num_threads); u64 kr[4]; if(u_ge_n(kk)) u_sub_n(kr,kk); else {kr[0]=kk[0];kr[1]=kk[1];kr[2]=kk[2];kr[3]=kk[3];} u64 lk[4],l2k[4]; mulmod_n(lk,(const u64*)LAMc,kr); mulmod_n(l2k,(const u64*)LAMc,lk); found_key[0]=l2k[0];found_key[1]=l2k[1];found_key[2]=l2k[2];found_key[3]=l2k[3]; *found_pos=pos3; } return; }
    }
  }
}

// selftest: x của k*G cho m khoá
extern "C" __global__ void selftest_kernel(const u64* ks,int m,u64* outx){
  int tid=blockIdx.x*blockDim.x+threadIdx.x; if(tid>=m) return;
  u64 k[4]; k[0]=ks[tid*4];k[1]=ks[tid*4+1];k[2]=ks[tid*4+2];k[3]=ks[tid*4+3];
  gej P; scalar_mul(&P,k); fe x; affine_x(&x,&P);
  outx[tid*4]=x.n[0];outx[tid*4+1]=x.n[1];outx[tid*4+2]=x.n[2];outx[tid*4+3]=x.n[3];
}
"#;
