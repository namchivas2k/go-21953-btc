// scan.cu — kernel + lớp host C cho bản dò secp256k1 trên GPU.
// Biên dịch bằng nvcc thành thư viện tĩnh libsecp_scan.a (xem gpu/build.sh).
//
// CHƯA kiểm nghiệm trên phần cứng — validate bằng `gpuscan -selftest` trước.
#include <cuda_runtime.h>
#include <stdio.h>
#include "secp256k1.cuh"
#include "scan.h"

static uint64_t* d_targets = nullptr; // n*4 limb
static int       h_numTargets = 0;

__device__ int      d_foundFlag;
__device__ uint64_t d_foundKey[4];
__device__ int      d_foundIdx;

#define CK(call) do{ cudaError_t e=(call); if(e!=cudaSuccess){ fprintf(stderr,"CUDA: %s\n",cudaGetErrorString(e)); return -1; } }while(0)

__global__ void scan_kernel(const uint64_t* startLimbs, int numThreads,
                            const uint64_t* targets, int numTargets,
                            unsigned long long steps){
  int tid = blockIdx.x*blockDim.x + threadIdx.x;
  if(tid>=numThreads) return;

  fe k; k.n[0]=startLimbs[tid*4+0]; k.n[1]=startLimbs[tid*4+1]; k.n[2]=startLimbs[tid*4+2]; k.n[3]=startLimbs[tid*4+3];
  fe gx; fe_copy(&gx,(const fe*)GX); fe gy; fe_copy(&gy,(const fe*)GY);

  gej P; scalar_mul_G(&P,&k);   // P = k*G (một lần/thread)
  fe kcur; fe_copy(&kcur,&k);

  fe bufX[GPU_BATCH], bufZ[GPU_BATCH], prefix[GPU_BATCH+1];
  unsigned long long done=0;
  while(done<steps){
    if(d_foundFlag) return;
    int cnt=0; fe batchStart; fe_copy(&batchStart,&kcur);
    while(cnt<GPU_BATCH && done<steps){
      fe_copy(&bufX[cnt],&P.X); fe_copy(&bufZ[cnt],&P.Z);
      gej np; gej_add_affine(&np,&P,&gx,&gy); P=np;
      fe_add_u64(&kcur,&kcur,1ULL);
      cnt++; done++;
    }
    // Montgomery batch inversion cho cnt điểm (1 nghịch đảo duy nhất).
    fe_set_u64(&prefix[0],1);
    for(int i=0;i<cnt;i++) fe_mul(&prefix[i+1],&prefix[i],&bufZ[i]);
    fe inv; fe_inv(&inv,&prefix[cnt]);
    for(int i=cnt-1;i>=0;i--){
      fe zinv; fe_mul(&zinv,&inv,&prefix[i]);
      fe_mul(&inv,&inv,&bufZ[i]);
      fe zinv2; fe_sqr(&zinv2,&zinv);
      fe xa; fe_mul(&xa,&bufX[i],&zinv2);
      for(int t=0;t<numTargets;t++){
        if(xa.n[0]==targets[t*4+0]&&xa.n[1]==targets[t*4+1]&&xa.n[2]==targets[t*4+2]&&xa.n[3]==targets[t*4+3]){
          if(atomicCAS(&d_foundFlag,0,1)==0){
            fe key; fe_add_u64(&key,&batchStart,(uint64_t)i);
            d_foundKey[0]=key.n[0]; d_foundKey[1]=key.n[1]; d_foundKey[2]=key.n[2]; d_foundKey[3]=key.n[3];
            d_foundIdx=t;
          }
          return;
        }
      }
    }
  }
}

__global__ void selftest_kernel(const uint64_t* kLimbs, int n, uint64_t* outX){
  int tid = blockIdx.x*blockDim.x + threadIdx.x;
  if(tid>=n) return;
  fe k; k.n[0]=kLimbs[tid*4+0]; k.n[1]=kLimbs[tid*4+1]; k.n[2]=kLimbs[tid*4+2]; k.n[3]=kLimbs[tid*4+3];
  gej P; scalar_mul_G(&P,&k);
  fe x; gej_x_affine(&x,&P);
  outX[tid*4+0]=x.n[0]; outX[tid*4+1]=x.n[1]; outX[tid*4+2]=x.n[2]; outX[tid*4+3]=x.n[3];
}

extern "C" int secp_gpu_init(const unsigned long long* targetLimbs, int n){
  h_numTargets = n;
  CK(cudaMalloc(&d_targets, (size_t)n*4*sizeof(uint64_t)));
  CK(cudaMemcpy(d_targets, targetLimbs, (size_t)n*4*sizeof(uint64_t), cudaMemcpyHostToDevice));
  return 0;
}

extern "C" int secp_gpu_scan(const unsigned long long* startLimbs, int numThreads,
                             unsigned long long steps,
                             unsigned long long* foundKeyLimbs, int* foundIdx){
  uint64_t* d_start=nullptr;
  CK(cudaMalloc(&d_start, (size_t)numThreads*4*sizeof(uint64_t)));
  CK(cudaMemcpy(d_start, startLimbs, (size_t)numThreads*4*sizeof(uint64_t), cudaMemcpyHostToDevice));

  int zero=0; CK(cudaMemcpyToSymbol(d_foundFlag,&zero,sizeof(int)));

  int block=256, grid=(numThreads+block-1)/block;
  scan_kernel<<<grid,block>>>(d_start,numThreads,d_targets,h_numTargets,steps);
  CK(cudaDeviceSynchronize());

  int flag=0; CK(cudaMemcpyFromSymbol(&flag,d_foundFlag,sizeof(int)));
  if(flag){
    CK(cudaMemcpyFromSymbol(foundKeyLimbs,d_foundKey,4*sizeof(uint64_t)));
    CK(cudaMemcpyFromSymbol(foundIdx,d_foundIdx,sizeof(int)));
  }
  cudaFree(d_start);
  return flag ? 1 : 0;
}

extern "C" void secp_gpu_free(void){ if(d_targets){ cudaFree(d_targets); d_targets=nullptr; } }

extern "C" int secp_gpu_selftest(const unsigned long long* kLimbs, int n, unsigned long long* outXLimbs){
  uint64_t *d_k=nullptr,*d_out=nullptr;
  CK(cudaMalloc(&d_k,(size_t)n*4*sizeof(uint64_t)));
  CK(cudaMalloc(&d_out,(size_t)n*4*sizeof(uint64_t)));
  CK(cudaMemcpy(d_k,kLimbs,(size_t)n*4*sizeof(uint64_t),cudaMemcpyHostToDevice));
  int block=128, grid=(n+block-1)/block;
  selftest_kernel<<<grid,block>>>(d_k,n,d_out);
  CK(cudaDeviceSynchronize());
  CK(cudaMemcpy(outXLimbs,d_out,(size_t)n*4*sizeof(uint64_t),cudaMemcpyDeviceToHost));
  cudaFree(d_k); cudaFree(d_out);
  return 0;
}
