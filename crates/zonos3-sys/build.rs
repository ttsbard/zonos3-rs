// build.rs for zonos3-sys: configures and builds the C ABI wrapper (native/
// CMakeLists.txt) over the upstream ZONOS3-Mini ggml server pipeline with
// MSVC, then links the produced static libraries.
//
// Why not the `cmake` crate: this machine (and CI shells like it) may carry
// case-duplicate environment variables (HTTP_PROXY/http_proxy, ...) that crash
// MSBuild's ProcessStartInfo, and leaked GIT_CONFIG_* without keys that break
// git. We therefore build the child environment explicitly: case-deduplicated
// (last wins) and stripped of GIT_CONFIG_*.
use std::collections::BTreeMap;
use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=native/CMakeLists.txt");
    println!("cargo:rerun-if-changed=native/zonos3_capi.cpp");
    println!("cargo:rerun-if-changed=native/zonos3_capi.h");
    println!("cargo:rerun-if-env-changed=ZONOS3_CMAKE_GENERATOR");
    println!("cargo:rerun-if-env-changed=ZONOS3_CMAKE_TOOLSET");
    println!("cargo:rerun-if-env-changed=ZONOS3_UPSTREAM");

    let manifest_dir = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let out_dir = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let native = manifest_dir.join("native");

    let upstream = env::var_os("ZONOS3_UPSTREAM")
        .map(PathBuf::from)
        .unwrap_or_else(|| manifest_dir.join("../../vendor/ZONOS3-Mini/servers/ggml"));
    let upstream = fs::canonicalize(&upstream).unwrap_or_else(|e| {
        panic!(
            "upstream ZONOS3-Mini tree not found at {} ({e}). Clone the pinned \
             revision and its submodules: git clone <repo> vendor/ZONOS3-Mini && \
             git -C vendor/ZONOS3-Mini checkout 9d9dfaae33f8b8303f22966e7b047fb976f261b2 && \
             git -C vendor/ZONOS3-Mini submodule update --init servers/ggml/ggml \
             third_party/zyphra-textnorm",
            upstream.display()
        )
    });
    let upstream = strip_verbatim_prefix(&upstream);
    for required in ["ggml/include/ggml.h", "../../third_party/zyphra-textnorm/Cargo.toml"] {
        let p = upstream.join(required);
        if !p.exists() {
            panic!(
                "missing {} — init the submodules: git -C vendor/ZONOS3-Mini submodule \
                 update --init servers/ggml/ggml third_party/zyphra-textnorm",
                p.display()
            );
        }
    }

    // Watch the upstream and textnorm sources (resolved absolute paths, so an
    // overridden ZONOS3_UPSTREAM is tracked too) — never the target dirs, whose
    // churn would rebuild the crate on every build.
    let textnorm = strip_verbatim_prefix(&upstream.join("../../third_party/zyphra-textnorm"));
    println!("cargo:rerun-if-changed={}", upstream.display());
    println!("cargo:rerun-if-changed={}", textnorm.display());

    let build_dir = out_dir.join("build");
    let env_map = sanitized_env();

    let generator = env::var("ZONOS3_CMAKE_GENERATOR").ok().or_else(detect_generator);
    let toolset = env::var("ZONOS3_CMAKE_TOOLSET").ok().or_else(detect_toolset);

    let mut cfg = Command::new("cmake");
    cfg.current_dir(&manifest_dir)
        .arg("-S")
        .arg(&native)
        .arg("-B")
        .arg(&build_dir)
        .arg(format!("-DZONOS3_UPSTREAM={}", upstream.display()));
    if let Some(gen) = &generator {
        cfg.arg("-G").arg(gen);
        if gen.contains("Visual Studio") {
            cfg.arg("-A").arg("x64");
        }
    }
    if let Some(ts) = &toolset {
        cfg.arg("-T").arg(ts);
    }
    run(&mut cfg, &env_map, "cmake configure");

    let config = "Release"; // optimized C++ regardless of the Rust profile
    let mut build = Command::new("cmake");
    build
        .arg("--build")
        .arg(&build_dir)
        .arg("--config")
        .arg(config)
        .arg("--target")
        .arg("zonos3-capi")
        .arg("--parallel");
    run(&mut build, &env_map, "cmake build");

    // Link everything the wrapper needs, dependents first (MSVC single pass).
    let libs = [
        "zonos3-capi",
        "zonos3-server-core",
        "zonos3",
        "zonos3-audio",
        "zonos3-text",
        "zonos3-lmdb",
        "zonos3-json-schema",
        "ggml",
        "ggml-base",
        "ggml-cpu",
        "zyphra_textnorm",
    ];
    let mut search_dirs = Vec::<PathBuf>::new();
    for lib in libs {
        let path = find_lib(&build_dir, lib).unwrap_or_else(|| {
            panic!("{lib}.lib not found under {}", build_dir.display())
        });
        let dir = path.parent().unwrap().to_path_buf();
        if !search_dirs.contains(&dir) {
            println!("cargo:rustc-link-search=native={}", dir.display());
            search_dirs.push(dir);
        }
        println!("cargo:rustc-link-lib=static={lib}");
    }
    // Rust std's MSVC system libraries used by the textnorm staticlib and the
    // server (mirrors the upstream CMakeLists INTERFACE_LINK_LIBRARIES), plus
    // advapi32 for LMDB's shared-memory mutex descriptor (mdb.c's
    // InitializeSecurityDescriptor / SetSecurityDescriptorDacl).
    for sys in ["ws2_32", "userenv", "ntdll", "bcrypt", "synchronization", "advapi32"] {
        println!("cargo:rustc-link-lib={sys}");
    }
}

fn run(cmd: &mut Command, env_map: &BTreeMap<OsString, OsString>, what: &str) {
    cmd.env_clear().envs(env_map);
    let status = cmd
        .status()
        .unwrap_or_else(|e| panic!("failed to start {what} ({e})"));
    if !status.success() {
        panic!("{what} failed with {status}");
    }
}

/// Case-insensitively deduplicated process environment (last write wins),
/// without the GIT_CONFIG_* overrides that arrive without their keys in some
/// shells and break every git invocation of CMake/cargo.
fn sanitized_env() -> BTreeMap<OsString, OsString> {
    let mut by_lower: BTreeMap<String, (OsString, OsString)> = BTreeMap::new();
    for (k, v) in env::vars_os() {
        if k.to_string_lossy().starts_with("GIT_CONFIG_") {
            continue;
        }
        by_lower.insert(k.to_string_lossy().to_lowercase(), (k, v));
    }
    by_lower.into_values().collect()
}

fn vswhere(args: &[&str]) -> Option<String> {
    let root = env::var_os("ProgramFiles(x86)")?;
    let exe = Path::new(&root)
        .join("Microsoft Visual Studio/Installer/vswhere.exe");
    let out = Command::new(exe)
        .args(args)
        .env_clear()
        .envs(sanitized_env())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    Some(text.lines().next()?.trim().to_string())
}

fn vs_install() -> Option<(String, String)> {
    let base_args = [
        "-latest",
        "-products",
        "*",
        "-requires",
        "Microsoft.VisualStudio.Component.VC.Tools.x86.x64",
        "-property",
    ];
    let path = vswhere(&{
        let mut a = base_args.to_vec();
        a.push("installationPath");
        a
    })?;
    let version = vswhere(&{
        let mut a = base_args.to_vec();
        a.push("installationVersion");
        a
    })?;
    Some((path, version))
}

fn detect_generator() -> Option<String> {
    let (_, version) = vs_install()?;
    let major: u64 = version.split('.').next()?.parse().ok()?;
    Some(
        match major {
            18 => "Visual Studio 18 2026",
            17 => "Visual Studio 17 2022",
            16 => "Visual Studio 16 2019",
            _ => return None,
        }
        .to_string(),
    )
}

/// The newest installed MSVC platform toolset (e.g. v145): CMake's VS
/// generators default to a toolset name that may not be installed.
fn detect_toolset() -> Option<String> {
    let (path, _) = vs_install()?;
    let mut best: Option<(u32, String)> = None;
    let vc = Path::new(&path).join("MSBuild/Microsoft/VC");
    for version_dir in fs::read_dir(vc).ok()?.flatten() {
        let toolsets = version_dir
            .path()
            .join("Platforms/x64/PlatformToolsets");
        for ts in fs::read_dir(toolsets).into_iter().flatten().flatten() {
            let name = ts.file_name().to_string_lossy().into_owned();
            let Some(num) = name.strip_prefix('v').and_then(|n| n.parse::<u32>().ok()) else {
                continue;
            };
            if best.as_ref().is_none_or(|(b, _)| num > *b) {
                best = Some((num, name));
            }
        }
    }
    best.map(|(_, name)| name)
}

fn find_lib(root: &Path, name: &str) -> Option<PathBuf> {
    let want = format!("{name}.lib");
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in fs::read_dir(&dir).ok()?.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name() == Some(OsStr::new(&want)) {
                return Some(path);
            }
        }
    }
    None
}

/// Remove Windows verbatim prefix (\\?\) from an absolute path while preserving
/// UNC paths (\\?\UNC\... -> \\...). Other paths are returned unchanged.
fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(r"\\").join(rest);
    }
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        return PathBuf::from(rest);
    }
    path.to_path_buf()
}
