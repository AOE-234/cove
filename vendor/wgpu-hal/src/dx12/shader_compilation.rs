use alloc::{ffi::CString, string::String};
use core::{ffi::c_void, fmt::Write as _, ptr};
use std::sync::OnceLock;

use windows::{
    core::PCSTR,
    Win32::Graphics::Direct3D::{Fxc::D3DCOMPILE_ENABLE_STRICTNESS, ID3DBlob, D3D_SHADER_MACRO},
};

use super::{compiled, CompiledShader, D3DBlob, DynLib};

/// Windows' own compiler, loaded when something is not in `compiled`.
#[derive(Default)]
pub(super) struct Compiler {
    fxc: OnceLock<FxcLib>,
}

type D3DCompileFn = unsafe extern "system" fn(
    psrcdata: *const c_void,
    srcdatasize: usize,
    psourcename: PCSTR,
    pdefines: *const D3D_SHADER_MACRO,
    pinclude: *mut c_void,
    pentrypoint: PCSTR,
    ptarget: PCSTR,
    flags1: u32,
    flags2: u32,
    ppcode: *mut *mut c_void,
    pperrormsgs: *mut *mut c_void,
) -> windows_core::HRESULT;

struct FxcLib {
    // `d3dcompile_fn` points into `_lib`, so `_lib` must be held for as long
    // as we want to keep compiling shaders with FXC.
    _lib: DynLib,
    d3dcompile_fn: D3DCompileFn,
}

impl FxcLib {
    fn new() -> Result<Self, String> {
        const PATH: &str = "d3dcompiler_47.dll";
        let failed = |e: &dyn core::fmt::Display| format!("Failed to load {PATH}: {e}");

        let lib = unsafe { DynLib::new(PATH) }.map_err(|e| failed(&e))?;
        let d3dcompile_fn = *unsafe { lib.get::<D3DCompileFn>(c"D3DCompile".to_bytes()) }
            .map_err(|e| failed(&e))?;

        Ok(Self {
            _lib: lib,
            d3dcompile_fn,
        })
    }
}

impl Compiler {
    /// Compiles `source` for `stage`, as `vs_5_1`. An error is in FXC's words.
    pub(super) fn compile(
        &self,
        source: &str,
        entry_point: &str,
        stage: &str,
    ) -> Result<CompiledShader, String> {
        let flags = D3DCOMPILE_ENABLE_STRICTNESS;

        let key = compiled::key(source, entry_point, stage, flags);
        if let Some(program) = compiled::find(key) {
            return Ok(CompiledShader::Kept(program));
        }

        let fxc = match self.fxc.get() {
            Some(fxc) => fxc,
            None => {
                let loaded = FxcLib::new()?;
                self.fxc.get_or_init(|| loaded)
            }
        };

        let entry_point = CString::new(entry_point).map_err(|e| format!("{e}"))?;
        let stage = CString::new(stage).map_err(|e| format!("{e}"))?;
        let mut program = None::<ID3DBlob>;
        let mut error = None::<ID3DBlob>;
        let result = unsafe {
            (fxc.d3dcompile_fn)(
                source.as_ptr().cast(),
                source.len(),
                PCSTR::null(),
                ptr::null(),
                ptr::null_mut(),
                PCSTR(entry_point.as_ptr().cast()),
                PCSTR(stage.as_ptr().cast()),
                flags,
                0,
                <*mut _>::cast(&mut program),
                <*mut _>::cast(&mut error),
            )
        };

        match (result.ok(), program) {
            (Ok(()), Some(program)) => {
                let program = D3DBlob(program);
                #[cfg(debug_assertions)]
                compiled::missed(key, unsafe { program.as_slice() });
                Ok(CompiledShader::Fxc(program))
            }
            (result, _) => {
                let mut message = format!("FXC D3DCompile error ({result:?})");
                if let Some(error) = error.map(D3DBlob) {
                    let words = String::from_utf8_lossy(unsafe { error.as_slice() });
                    let _ = write!(message, ": {words}");
                }
                Err(message)
            }
        }
    }
}
