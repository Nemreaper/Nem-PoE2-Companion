//! Isolated Windows x64 Lua 5.1 / LuaJIT FFI host for PoB2 headless calculation.
//!
//! All `unsafe` Lua C-API and Win32 `LoadLibraryExW` calls in the entire workspace
//! live here, strictly outside `NemPoE2Companion.exe`.

use std::ffi::{CStr, CString, c_char, c_int, c_void};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::OnceLock;
use std::time::Instant;

use flate2::Compression;
use flate2::read::{GzDecoder, ZlibDecoder};
use flate2::write::{GzEncoder, ZlibEncoder};

const LUA_GLOBALSINDEX: c_int = -10002;
const LUA_TNUMBER: c_int = 3;
const LUA_TSTRING: c_int = 4;
const LUA_TTABLE: c_int = 5;

const MAX_INFLATE_BYTES: usize = 32 * 1024 * 1024;

#[repr(C)]
struct LuaState {
    _private: [u8; 0],
}

type LuaCFunction = unsafe extern "C" fn(*mut LuaState) -> c_int;

#[derive(Clone, Copy)]
struct LuaApi {
    lua_l_newstate: unsafe extern "C" fn() -> *mut LuaState,
    lua_l_openlibs: unsafe extern "C" fn(*mut LuaState),
    lua_close: unsafe extern "C" fn(*mut LuaState),
    lua_l_loadfile: unsafe extern "C" fn(*mut LuaState, *const c_char) -> c_int,
    lua_pcall: unsafe extern "C" fn(*mut LuaState, c_int, c_int, c_int) -> c_int,
    lua_getfield: unsafe extern "C" fn(*mut LuaState, c_int, *const c_char),
    lua_setfield: unsafe extern "C" fn(*mut LuaState, c_int, *const c_char),
    lua_pushlstring: unsafe extern "C" fn(*mut LuaState, *const c_char, usize),
    lua_pushstring: unsafe extern "C" fn(*mut LuaState, *const c_char),
    lua_pushcclosure: unsafe extern "C" fn(*mut LuaState, LuaCFunction, c_int),
    lua_pushboolean: unsafe extern "C" fn(*mut LuaState, c_int),
    lua_pushnil: unsafe extern "C" fn(*mut LuaState),
    lua_pushnumber: unsafe extern "C" fn(*mut LuaState, f64),
    lua_tolstring: unsafe extern "C" fn(*mut LuaState, c_int, *mut usize) -> *const c_char,
    lua_tonumber: unsafe extern "C" fn(*mut LuaState, c_int) -> f64,
    lua_toboolean: unsafe extern "C" fn(*mut LuaState, c_int) -> c_int,
    lua_type: unsafe extern "C" fn(*mut LuaState, c_int) -> c_int,
    lua_settop: unsafe extern "C" fn(*mut LuaState, c_int),
    lua_gettop: unsafe extern "C" fn(*mut LuaState) -> c_int,
}

// SAFETY: LuaApi contains only immutable function pointers loaded once from lua51.dll
// and kept alive for the lifetime of the worker process.
unsafe impl Send for LuaApi {}
// SAFETY: Function pointers are immutable and safe to read concurrently.
unsafe impl Sync for LuaApi {}

static GLOBAL_LUA_API: OnceLock<LuaApi> = OnceLock::new();
static START_INSTANT: OnceLock<Instant> = OnceLock::new();

#[cfg(windows)]
mod win_loader {
    use std::ffi::{CString, c_char, c_void};
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;

    const LOAD_LIBRARY_SEARCH_APPLICATION_DIR: u32 = 0x0000_0200;
    const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0000_0800;

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn LoadLibraryExW(
            lp_lib_file_name: *const u16,
            h_file: *mut c_void,
            dw_flags: u32,
        ) -> *mut c_void;
        fn GetProcAddress(h_module: *mut c_void, lp_proc_name: *const c_char) -> *const c_void;
        fn GetLastError() -> u32;
    }

    pub struct LoadedLibrary {
        handle: *mut c_void,
    }

    impl LoadedLibrary {
        /// Loads `dll_path` strictly with `LOAD_LIBRARY_SEARCH_APPLICATION_DIR`
        /// (falling back only to `LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32`
        /// so OS CRT/Kernel32 imports resolve without ever searching CWD or `%PATH%`).
        pub fn load_from_app_dir(dll_path: &Path) -> Result<Self, String> {
            let wide: Vec<u16> = dll_path
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();

            // SAFETY: `wide` is a valid NUL-terminated UTF-16 path string and `h_file` is null per Win32 docs.
            let mut handle = unsafe {
                LoadLibraryExW(
                    wide.as_ptr(),
                    std::ptr::null_mut(),
                    LOAD_LIBRARY_SEARCH_APPLICATION_DIR,
                )
            };
            if handle.is_null() {
                // SAFETY: Same valid NUL-terminated UTF-16 path; adds SYSTEM32 strictly for OS DLLs.
                handle = unsafe {
                    LoadLibraryExW(
                        wide.as_ptr(),
                        std::ptr::null_mut(),
                        LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32,
                    )
                };
            }
            if handle.is_null() {
                // SAFETY: `GetLastError` reads thread-local Win32 error code with no preconditions.
                let err = unsafe { GetLastError() };
                return Err(format!(
                    "LoadLibraryExW failed for '{}' (win32 error {err})",
                    dll_path.display()
                ));
            }
            Ok(Self { handle })
        }

        pub fn symbol(&self, name: &str) -> Result<*const c_void, String> {
            let cname = CString::new(name).map_err(|e| e.to_string())?;
            // SAFETY: `self.handle` is a valid loaded HMODULE and `cname` is NUL-terminated ASCII.
            let ptr = unsafe { GetProcAddress(self.handle, cname.as_ptr()) };
            if ptr.is_null() {
                return Err(format!("lua51.dll missing required symbol '{name}'"));
            }
            Ok(ptr)
        }
    }
}

#[cfg(not(windows))]
compile_error!("pob2-worker is Windows x64-only (loads PoB2 lua51.dll)");

/// Output snapshot returned by PoB2 calculation engine.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct CalcStats {
    pub combined_dps: f64,
    pub total_ehp: f64,
    pub life: f64,
    pub energy_shield: f64,
    pub main_skill: String,
}

/// Embedded LuaJIT runtime loaded from `./lua51.dll` inside `<runtime_dir>`.
pub struct Pob2LuaRuntime {
    api: LuaApi,
    state: *mut LuaState,
    _lib: win_loader::LoadedLibrary,
}

impl Drop for Pob2LuaRuntime {
    fn drop(&mut self) {
        if !self.state.is_null() {
            // SAFETY: `self.state` is a valid LuaState owned exclusively by `self`.
            unsafe {
                (self.api.lua_close)(self.state);
            }
            self.state = std::ptr::null_mut();
        }
    }
}

fn load_lua_api(lib: &win_loader::LoadedLibrary) -> Result<LuaApi, String> {
    macro_rules! sym {
        ($name:literal, $ty:ty) => {{
            let raw = lib.symbol($name)?;
            // SAFETY: `raw` is a non-null function pointer exported by lua51.dll matching Lua 5.1 C ABI.
            unsafe { std::mem::transmute::<*const c_void, $ty>(raw) }
        }};
    }

    Ok(LuaApi {
        lua_l_newstate: sym!("luaL_newstate", unsafe extern "C" fn() -> *mut LuaState),
        lua_l_openlibs: sym!("luaL_openlibs", unsafe extern "C" fn(*mut LuaState)),
        lua_close: sym!("lua_close", unsafe extern "C" fn(*mut LuaState)),
        lua_l_loadfile: sym!(
            "luaL_loadfile",
            unsafe extern "C" fn(*mut LuaState, *const c_char) -> c_int
        ),
        lua_pcall: sym!(
            "lua_pcall",
            unsafe extern "C" fn(*mut LuaState, c_int, c_int, c_int) -> c_int
        ),
        lua_getfield: sym!(
            "lua_getfield",
            unsafe extern "C" fn(*mut LuaState, c_int, *const c_char)
        ),
        lua_setfield: sym!(
            "lua_setfield",
            unsafe extern "C" fn(*mut LuaState, c_int, *const c_char)
        ),
        lua_pushlstring: sym!(
            "lua_pushlstring",
            unsafe extern "C" fn(*mut LuaState, *const c_char, usize)
        ),
        lua_pushstring: sym!(
            "lua_pushstring",
            unsafe extern "C" fn(*mut LuaState, *const c_char)
        ),
        lua_pushcclosure: sym!(
            "lua_pushcclosure",
            unsafe extern "C" fn(*mut LuaState, LuaCFunction, c_int)
        ),
        lua_pushboolean: sym!(
            "lua_pushboolean",
            unsafe extern "C" fn(*mut LuaState, c_int)
        ),
        lua_pushnil: sym!("lua_pushnil", unsafe extern "C" fn(*mut LuaState)),
        lua_pushnumber: sym!("lua_pushnumber", unsafe extern "C" fn(*mut LuaState, f64)),
        lua_tolstring: sym!(
            "lua_tolstring",
            unsafe extern "C" fn(*mut LuaState, c_int, *mut usize) -> *const c_char
        ),
        lua_tonumber: sym!(
            "lua_tonumber",
            unsafe extern "C" fn(*mut LuaState, c_int) -> f64
        ),
        lua_toboolean: sym!(
            "lua_toboolean",
            unsafe extern "C" fn(*mut LuaState, c_int) -> c_int
        ),
        lua_type: sym!(
            "lua_type",
            unsafe extern "C" fn(*mut LuaState, c_int) -> c_int
        ),
        lua_settop: sym!("lua_settop", unsafe extern "C" fn(*mut LuaState, c_int)),
        lua_gettop: sym!("lua_gettop", unsafe extern "C" fn(*mut LuaState) -> c_int),
    })
}

fn inflate_bytes(input: &[u8]) -> Result<Vec<u8>, String> {
    if input.is_empty() {
        return Ok(Vec::new());
    }
    let is_gzip = input.len() >= 2 && input[0] == 0x1f && input[1] == 0x8b;
    let mut out = Vec::new();
    let mut chunk = [0u8; 8192];
    if is_gzip {
        let mut decoder = GzDecoder::new(input);
        loop {
            let n = decoder.read(&mut chunk).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            if out.len().saturating_add(n) > MAX_INFLATE_BYTES {
                return Err("Inflate output exceeded 32 MiB safety cap".to_string());
            }
            out.extend_from_slice(&chunk[..n]);
        }
    } else {
        let mut decoder = ZlibDecoder::new(input);
        loop {
            let n = decoder.read(&mut chunk).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            if out.len().saturating_add(n) > MAX_INFLATE_BYTES {
                return Err("Inflate output exceeded 32 MiB safety cap".to_string());
            }
            out.extend_from_slice(&chunk[..n]);
        }
    }
    Ok(out)
}

fn deflate_bytes(input: &[u8], is_gzip: bool) -> Result<Vec<u8>, String> {
    if is_gzip {
        let mut enc = GzEncoder::new(Vec::new(), Compression::default());
        enc.write_all(input).map_err(|e| e.to_string())?;
        enc.finish().map_err(|e| e.to_string())
    } else {
        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        enc.write_all(input).map_err(|e| e.to_string())?;
        enc.finish().map_err(|e| e.to_string())
    }
}

unsafe extern "C" fn lua_host_inflate(l: *mut LuaState) -> c_int {
    let Some(api) = GLOBAL_LUA_API.get() else {
        return 0;
    };
    let mut len: usize = 0;
    // SAFETY: `l` is a valid LuaState passed by LuaJIT; index 1 is read via Lua C-API.
    let ptr = unsafe { (api.lua_tolstring)(l, 1, &mut len) };
    if ptr.is_null() {
        // SAFETY: Pushing nil and error message onto valid Lua stack `l`.
        unsafe {
            (api.lua_pushnil)(l);
            let msg = c"Inflate expects a string argument";
            (api.lua_pushstring)(l, msg.as_ptr());
        }
        return 2;
    }
    // SAFETY: Lua guarantees `ptr` points to `len` readable bytes while value remains on stack.
    let input = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len) };
    match inflate_bytes(input) {
        Ok(bytes) => {
            // SAFETY: Pushing byte buffer onto valid Lua stack `l`.
            unsafe {
                (api.lua_pushlstring)(l, bytes.as_ptr().cast::<c_char>(), bytes.len());
            }
            1
        }
        Err(err) => {
            // SAFETY: Pushing nil and error string onto valid Lua stack `l`.
            unsafe {
                (api.lua_pushnil)(l);
                (api.lua_pushlstring)(l, err.as_ptr().cast::<c_char>(), err.len());
            }
            2
        }
    }
}

unsafe extern "C" fn lua_host_deflate(l: *mut LuaState) -> c_int {
    let Some(api) = GLOBAL_LUA_API.get() else {
        return 0;
    };
    let mut len: usize = 0;
    // SAFETY: `l` is a valid LuaState passed by LuaJIT; index 1 is read via Lua C-API.
    let ptr = unsafe { (api.lua_tolstring)(l, 1, &mut len) };
    if ptr.is_null() {
        // SAFETY: Pushing nil and error string onto valid Lua stack `l`.
        unsafe {
            (api.lua_pushnil)(l);
            let msg = c"Deflate expects a string argument";
            (api.lua_pushstring)(l, msg.as_ptr());
        }
        return 2;
    }
    // SAFETY: Reading optional boolean argument at stack index 2 on valid LuaState `l`.
    let is_gzip = unsafe { (api.lua_gettop)(l) >= 2 && (api.lua_toboolean)(l, 2) != 0 };
    // SAFETY: Lua guarantees `ptr` points to `len` readable bytes while value remains on stack.
    let input = unsafe { std::slice::from_raw_parts(ptr.cast::<u8>(), len) };
    match deflate_bytes(input, is_gzip) {
        Ok(bytes) => {
            // SAFETY: Pushing compressed byte buffer onto valid Lua stack `l`.
            unsafe {
                (api.lua_pushlstring)(l, bytes.as_ptr().cast::<c_char>(), bytes.len());
            }
            1
        }
        Err(err) => {
            // SAFETY: Pushing nil and error string onto valid Lua stack `l`.
            unsafe {
                (api.lua_pushnil)(l);
                (api.lua_pushlstring)(l, err.as_ptr().cast::<c_char>(), err.len());
            }
            2
        }
    }
}

unsafe extern "C" fn lua_host_get_time(l: *mut LuaState) -> c_int {
    let Some(api) = GLOBAL_LUA_API.get() else {
        return 0;
    };
    let elapsed_ms = START_INSTANT
        .get_or_init(Instant::now)
        .elapsed()
        .as_millis() as f64;
    // SAFETY: Pushing number onto valid Lua stack `l`.
    unsafe {
        (api.lua_pushnumber)(l, elapsed_ms);
    }
    1
}

impl Pob2LuaRuntime {
    /// Boots PoB2's headless LuaJIT engine from `runtime_dir`, pinning CWD to
    /// `<runtime_dir>/src`, loading `./lua51.dll` strictly from the app dir,
    /// registering Rust `flate2` `Inflate`/`Deflate` globals, and executing
    /// `HeadlessWrapper.lua`.
    pub fn boot(runtime_dir: &Path) -> Result<Self, String> {
        let _ = START_INSTANT.get_or_init(Instant::now);

        let src_dir = runtime_dir.join("src");
        let lua_dll = runtime_dir.join("lua51.dll");
        let wrapper_lua = runtime_dir.join("HeadlessWrapper.lua");

        if !src_dir.is_dir() {
            return Err(format!("Missing PoB2 src directory: {}", src_dir.display()));
        }
        if !lua_dll.is_file() {
            return Err(format!("Missing lua51.dll: {}", lua_dll.display()));
        }
        if !wrapper_lua.is_file() {
            return Err(format!(
                "Missing HeadlessWrapper.lua: {}",
                wrapper_lua.display()
            ));
        }

        // Pin process CWD strictly to `<runtime_dir>/src` before Lua executes any `dofile`.
        std::env::set_current_dir(&src_dir)
            .map_err(|e| format!("Failed to set CWD to '{}': {e}", src_dir.display()))?;

        let lib = win_loader::LoadedLibrary::load_from_app_dir(&lua_dll)?;
        let api = load_lua_api(&lib)?;
        let _ = GLOBAL_LUA_API.set(api);

        // SAFETY: `luaL_newstate` allocates a fresh LuaState with no preconditions.
        let state = unsafe { (api.lua_l_newstate)() };
        if state.is_null() {
            return Err("luaL_newstate returned null".to_string());
        }

        let mut rt = Self {
            api,
            state,
            _lib: lib,
        };

        // SAFETY: `rt.state` is a valid newly allocated LuaState.
        unsafe {
            (rt.api.lua_l_openlibs)(rt.state);
        }

        // Isolate runtime and ephemeral user paths before running HeadlessWrapper.lua.
        let runtime_str = runtime_dir.to_string_lossy().replace('\\', "/");
        let user_dir = std::env::temp_dir()
            .join(format!("nem-pob2-worker-{}", std::process::id()))
            .to_string_lossy()
            .replace('\\', "/");

        rt.set_global_string("__NEM_POB2_RUNTIME_DIR__", &runtime_str);
        rt.set_global_string("__NEM_POB2_USER_DIR__", &user_dir);
        rt.set_global_cfunc("__nem_inflate", lua_host_inflate);
        rt.set_global_cfunc("__nem_deflate", lua_host_deflate);
        rt.set_global_cfunc("__nem_get_time", lua_host_get_time);
        rt.set_global_cfunc("Inflate", lua_host_inflate);
        rt.set_global_cfunc("Deflate", lua_host_deflate);
        rt.set_global_cfunc("GetTime", lua_host_get_time);

        rt.run_file(&wrapper_lua)?;
        Ok(rt)
    }

    fn set_global_string(&mut self, name: &str, value: &str) {
        let cname = CString::new(name).expect("valid ASCII global name");
        // SAFETY: `self.state` is valid; pushes string then pops into global table.
        unsafe {
            (self.api.lua_pushlstring)(self.state, value.as_ptr().cast::<c_char>(), value.len());
            (self.api.lua_setfield)(self.state, LUA_GLOBALSINDEX, cname.as_ptr());
        }
    }

    fn set_global_cfunc(&mut self, name: &str, func: LuaCFunction) {
        let cname = CString::new(name).expect("valid ASCII global name");
        // SAFETY: `self.state` is valid; pushes C function with 0 upvalues and assigns global.
        unsafe {
            (self.api.lua_pushcclosure)(self.state, func, 0);
            (self.api.lua_setfield)(self.state, LUA_GLOBALSINDEX, cname.as_ptr());
        }
    }

    fn pop_error_string(&mut self) -> String {
        let mut len: usize = 0;
        // SAFETY: Reads error string at top of Lua stack `-1` then pops it.
        unsafe {
            let ptr = (self.api.lua_tolstring)(self.state, -1, &mut len);
            let s = if ptr.is_null() {
                "unknown Lua error".to_string()
            } else {
                let slice = std::slice::from_raw_parts(ptr.cast::<u8>(), len);
                String::from_utf8_lossy(slice).into_owned()
            };
            (self.api.lua_settop)(self.state, -2);
            s
        }
    }

    fn run_file(&mut self, path: &Path) -> Result<(), String> {
        let path_str = path.to_string_lossy();
        let cpath = CString::new(path_str.as_ref())
            .map_err(|e| format!("Invalid Lua file path '{}': {e}", path.display()))?;
        // SAFETY: `self.state` is valid and `cpath` is a NUL-terminated path string.
        let load_rc = unsafe { (self.api.lua_l_loadfile)(self.state, cpath.as_ptr()) };
        if load_rc != 0 {
            return Err(format!(
                "Failed to load '{}': {}",
                path.display(),
                self.pop_error_string()
            ));
        }
        // SAFETY: Loaded chunk is at top of stack; execute with 0 args and 0 results.
        let call_rc = unsafe { (self.api.lua_pcall)(self.state, 0, 0, 0) };
        if call_rc != 0 {
            return Err(format!(
                "Error executing '{}': {}",
                path.display(),
                self.pop_error_string()
            ));
        }
        Ok(())
    }

    pub fn load_build(&mut self, xml_text: &str) -> Result<(), String> {
        // SAFETY: Clears stack, pushes `__nem_load_build` and `xml_text`, invokes pcall.
        let rc = unsafe {
            (self.api.lua_settop)(self.state, 0);
            (self.api.lua_getfield)(self.state, LUA_GLOBALSINDEX, c"__nem_load_build".as_ptr());
            (self.api.lua_pushlstring)(
                self.state,
                xml_text.as_ptr().cast::<c_char>(),
                xml_text.len(),
            );
            (self.api.lua_pcall)(self.state, 1, 0, 0)
        };
        if rc != 0 {
            return Err(self.pop_error_string());
        }
        Ok(())
    }

    pub fn eval_swap(
        &mut self,
        slot_name: &str,
        candidate_item_raw: &str,
        include_ehp: bool,
    ) -> Result<(CalcStats, CalcStats), String> {
        // SAFETY: Clears stack, pushes `__nem_eval_swap` and 3 arguments, expects 2 result tables.
        let rc = unsafe {
            (self.api.lua_settop)(self.state, 0);
            (self.api.lua_getfield)(self.state, LUA_GLOBALSINDEX, c"__nem_eval_swap".as_ptr());
            (self.api.lua_pushlstring)(
                self.state,
                slot_name.as_ptr().cast::<c_char>(),
                slot_name.len(),
            );
            (self.api.lua_pushlstring)(
                self.state,
                candidate_item_raw.as_ptr().cast::<c_char>(),
                candidate_item_raw.len(),
            );
            (self.api.lua_pushboolean)(self.state, i32::from(include_ehp));
            (self.api.lua_pcall)(self.state, 3, 2, 0)
        };
        if rc != 0 {
            return Err(self.pop_error_string());
        }

        let base = self.read_stats_table(1)?;
        let candidate = self.read_stats_table(2)?;
        // SAFETY: Clears Lua stack after extracting both result tables.
        unsafe {
            (self.api.lua_settop)(self.state, 0);
        }
        Ok((base, candidate))
    }

    fn read_stats_table(&mut self, idx: c_int) -> Result<CalcStats, String> {
        // SAFETY: Checks that stack slot `idx` is a Lua table.
        let ty = unsafe { (self.api.lua_type)(self.state, idx) };
        if ty != LUA_TTABLE {
            return Err(format!("Expected Lua stats table at stack index {idx}"));
        }

        let combined_dps = self.read_table_f64(idx, c"combined_dps");
        let total_ehp = self.read_table_f64(idx, c"total_ehp");
        let life = self.read_table_f64(idx, c"life");
        let energy_shield = self.read_table_f64(idx, c"energy_shield");
        let main_skill = self.read_table_string(idx, c"main_skill");

        Ok(CalcStats {
            combined_dps,
            total_ehp,
            life,
            energy_shield,
            main_skill,
        })
    }

    fn read_table_f64(&mut self, table_idx: c_int, key: &CStr) -> f64 {
        // SAFETY: Reads numeric field from verified table at `table_idx` and pops the field value.
        unsafe {
            (self.api.lua_getfield)(self.state, table_idx, key.as_ptr());
            let val = if (self.api.lua_type)(self.state, -1) == LUA_TNUMBER {
                let n = (self.api.lua_tonumber)(self.state, -1);
                if n.is_finite() { n } else { 0.0 }
            } else {
                0.0
            };
            (self.api.lua_settop)(self.state, -2);
            val
        }
    }

    fn read_table_string(&mut self, table_idx: c_int, key: &CStr) -> String {
        let mut len: usize = 0;
        // SAFETY: Reads string field from verified table at `table_idx` and pops the field value.
        unsafe {
            (self.api.lua_getfield)(self.state, table_idx, key.as_ptr());
            let out = if (self.api.lua_type)(self.state, -1) == LUA_TSTRING {
                let ptr = (self.api.lua_tolstring)(self.state, -1, &mut len);
                if ptr.is_null() {
                    String::new()
                } else {
                    let slice = std::slice::from_raw_parts(ptr.cast::<u8>(), len);
                    String::from_utf8_lossy(slice).into_owned()
                }
            } else {
                String::new()
            };
            (self.api.lua_settop)(self.state, -2);
            out
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inflate_deflate_roundtrip_zlib_and_gzip() {
        let payload = b"<PathOfBuilding2><Build level=\"20\"/></PathOfBuilding2>";
        let z = deflate_bytes(payload, false).expect("zlib deflate");
        assert_eq!(inflate_bytes(&z).expect("zlib inflate"), payload);

        let g = deflate_bytes(payload, true).expect("gzip deflate");
        assert_eq!(&g[..2], &[0x1f, 0x8b]);
        assert_eq!(inflate_bytes(&g).expect("gzip inflate"), payload);
    }
}
