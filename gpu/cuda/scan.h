// scan.h — API C (extern "C") mà phía Go (cgo) gọi vào. Tất cả khoá/toạ độ truyền
// dạng mảng limb uint64 little-endian, 4 limb mỗi số.
#ifndef SECP_SCAN_H
#define SECP_SCAN_H
#ifdef __cplusplus
extern "C" {
#endif

// Nạp tập toạ độ X mục tiêu lên GPU. targetLimbs: n*4 limb. Trả 0 nếu OK.
int secp_gpu_init(const unsigned long long* targetLimbs, int n);

// Một "wave": mỗi thread (numThreads thread) bắt đầu từ startLimbs[thread] rồi quét
// `steps` bước (P+=G, batch inversion), so với tập mục tiêu. Nếu khớp, ghi khoá tìm
// được vào foundKeyLimbs[4] + chỉ số ví vào *foundIdx, trả 1. Không khớp trả 0, <0 lỗi.
int secp_gpu_scan(const unsigned long long* startLimbs, int numThreads,
                  unsigned long long steps,
                  unsigned long long* foundKeyLimbs, int* foundIdx);

void secp_gpu_free(void);

// Self-test: với n scalar kLimbs (n*4), tính toạ độ X affine của k*G, ghi ra
// outXLimbs (n*4). Dùng để so với bản CPU internal/curve. Trả 0 nếu OK.
int secp_gpu_selftest(const unsigned long long* kLimbs, int n, unsigned long long* outXLimbs);

#ifdef __cplusplus
}
#endif
#endif
