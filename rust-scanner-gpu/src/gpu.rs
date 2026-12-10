// gpu.rs — host CUDA qua cudarc: compile kernel (nvrtc) lúc chạy, nạp mục tiêu (đã
// sắp xếp) lên device, phóng scan từng wave. CHỈ chạy được trên máy có GPU + driver.
use crate::kernel::KERNEL_SRC;
use cudarc::driver::{CudaContext, CudaFunction, CudaSlice, CudaStream, LaunchConfig, PushKernelArg};
use cudarc::nvrtc::{compile_ptx_with_opts, CompileOptions};
use std::sync::Arc;

type Err = Box<dyn std::error::Error>;

pub struct Gpu {
    stream: Arc<CudaStream>,
    scan_fn: CudaFunction,
    self_fn: CudaFunction,
    d_targets: CudaSlice<u64>,
    n_targets: i32,
    _ctx: Arc<CudaContext>,
}

impl Gpu {
    // sorted_limbs: n*4 limb little-endian, ĐÃ sắp xếp tăng dần theo giá trị 256-bit.
    pub fn new(sorted_limbs: &[u64]) -> Result<Gpu, Err> {
        let ctx = CudaContext::new(0)?;
        let stream = ctx.default_stream();
        // nvrtc cần --device-int128 để dịch `unsigned __int128` trong kernel.
        let opts = CompileOptions {
            options: vec!["--device-int128".to_string()],
            ..Default::default()
        };
        let ptx = compile_ptx_with_opts(KERNEL_SRC, opts)?;
        let module = ctx.load_module(ptx)?;
        let scan_fn = module.load_function("scan_kernel")?;
        let self_fn = module.load_function("selftest_kernel")?;
        let d_targets = stream.memcpy_stod(sorted_limbs)?;
        let n_targets = (sorted_limbs.len() / 4) as i32;
        Ok(Gpu { stream, scan_fn, self_fn, d_targets, n_targets, _ctx: ctx })
    }

    // Một wave: thread tid xuất phát base + tid*steps, stride = num_threads.
    // Trả Some((key_limbs, pos_trong_mảng_sắp_xếp)) nếu trúng.
    pub fn scan(&self, base: [u64; 4], num_threads: i32, steps: u64) -> Result<Option<([u64; 4], usize)>, Err> {
        let d_base = self.stream.memcpy_stod(&base)?;
        let mut d_flag = self.stream.memcpy_stod(&[0i32])?;
        let mut d_key = self.stream.alloc_zeros::<u64>(4)?;
        let mut d_pos = self.stream.memcpy_stod(&[-1i32])?;
        let cfg = LaunchConfig {
            grid_dim: ((num_threads as u32).div_ceil(256), 1, 1),
            block_dim: (256, 1, 1),
            shared_mem_bytes: 0,
        };
        let mut b = self.stream.launch_builder(&self.scan_fn);
        b.arg(&d_base)
            .arg(&num_threads)
            .arg(&steps)
            .arg(&self.d_targets)
            .arg(&self.n_targets)
            .arg(&mut d_flag)
            .arg(&mut d_key)
            .arg(&mut d_pos);
        unsafe { b.launch(cfg)?; }
        self.stream.synchronize()?;
        let flag = self.stream.memcpy_dtov(&d_flag)?;
        if flag[0] != 0 {
            let k = self.stream.memcpy_dtov(&d_key)?;
            let pos = self.stream.memcpy_dtov(&d_pos)?;
            Ok(Some(([k[0], k[1], k[2], k[3]], pos[0] as usize)))
        } else {
            Ok(None)
        }
    }

    // Tính X của k*G cho từng khoá (để selftest so với CPU). ks: m*4 limb.
    pub fn selftest(&self, ks: &[u64]) -> Result<Vec<u64>, Err> {
        let m = (ks.len() / 4) as i32;
        let d_ks = self.stream.memcpy_stod(ks)?;
        let mut d_out = self.stream.alloc_zeros::<u64>(ks.len())?;
        let cfg = LaunchConfig {
            grid_dim: ((m as u32).div_ceil(128), 1, 1),
            block_dim: (128, 1, 1),
            shared_mem_bytes: 0,
        };
        let mut b = self.stream.launch_builder(&self.self_fn);
        b.arg(&d_ks).arg(&m).arg(&mut d_out);
        unsafe { b.launch(cfg)?; }
        self.stream.synchronize()?;
        Ok(self.stream.memcpy_dtov(&d_out)?)
    }
}
