use libloading::Library;
use std::{
    ffi::{CString, c_char, c_int},
    path::{Path, PathBuf},
};

type Start =
    unsafe extern "C" fn(*const c_char, *const c_char, *const c_char, *const c_char) -> c_int;
type Call = unsafe extern "C" fn();

pub(super) struct Sdk {
    revoke: Call,
    close: Call,
    _library: Library,
}

pub(super) fn library_path(bin: &Path) -> PathBuf {
    let filename = libloading::library_filename("heron-diagnostics");
    #[cfg(target_os = "macos")]
    return bin.join("../Frameworks").join(filename);
    #[cfg(not(target_os = "macos"))]
    bin.join(filename)
}

impl Sdk {
    pub fn start(bin: &Path, database: &Path, dsn: &str) -> Result<Self, String> {
        let helper = bin.join(format!("crashpad_handler{}", std::env::consts::EXE_SUFFIX));
        if !helper.is_file() {
            return Err("Crashpad handler is missing".into());
        }
        let path_string = |p: &Path| {
            CString::new(p.to_str().ok_or("Invalid diagnostics path")?)
                .map_err(|_| "Invalid diagnostics path")
        };
        let handler = path_string(&helper)?;
        let db = path_string(database)?;
        let dsn = CString::new(dsn).map_err(|_| "Invalid diagnostics endpoint")?;
        let label = CString::new(concat!("heron@", env!("CARGO_PKG_VERSION")))
            .map_err(|_| "Invalid application version")?;
        // SAFETY: the absolute library path belongs to the installed application.
        // reporter.c defines the three exported signatures. The SDK copies UTF-8
        // strings during start and the library stays loaded until after close.
        unsafe {
            let library = Library::new(library_path(bin)).map_err(|e| e.to_string())?;
            let start = *library
                .get::<Start>(b"heron_crash_start\0")
                .map_err(|e| e.to_string())?;
            let revoke = *library
                .get::<Call>(b"heron_crash_revoke\0")
                .map_err(|e| e.to_string())?;
            let close = *library
                .get::<Call>(b"heron_crash_close\0")
                .map_err(|e| e.to_string())?;
            if start(dsn.as_ptr(), db.as_ptr(), handler.as_ptr(), label.as_ptr()) != 0 {
                return Err("Crash SDK could not initialize".into());
            }
            Ok(Self {
                revoke,
                close,
                _library: library,
            })
        }
    }

    pub fn revoke(&self) {
        // SAFETY: start succeeded, and the retained library owns this entry point.
        unsafe { (self.revoke)() }
    }
}

impl Drop for Sdk {
    fn drop(&mut self) {
        // SAFETY: this unique SDK instance calls close once before the library unloads.
        unsafe { (self.close)() }
    }
}
