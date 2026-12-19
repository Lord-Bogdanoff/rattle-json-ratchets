use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const DEFAULT_RELEASE_BASE_URL: &str =
    "https://github.com/MuncleUscles/rattle-json-ratchets/releases/download/ffi-latest";
const ASSET_SO_NAME: &str = "librattle_json-x86_64-linux.so";
const ASSET_SHA256_NAME: &str = "librattle_json-x86_64-linux.so.sha256";
const LIB_FILENAME: &str = "librattle_json.so";

fn emit_link_directives(lib_dir: &Path) {
    println!("cargo:rustc-link-search=native={}", lib_dir.display());
    println!("cargo:rustc-link-lib=dylib=rattle_json");
    println!("cargo:rustc-link-arg=-Wl,-rpath,{}", lib_dir.display());
}

fn parse_expected_sha256(text: &str) -> Option<String> {
    let token = text.split_whitespace().next()?;
    if token.len() == 64 && token.bytes().all(|b| b.is_ascii_hexdigit()) {
        Some(token.to_ascii_lowercase())
    } else {
        None
    }
}

/// Pure-Rust FIPS 180-4 SHA-256 implementation (zero build-dependencies).
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];

    let mut state: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];

    let process_block = |state: &mut [u32; 8], block: &[u8; 64]| {
        let mut w = [0u32; 64];
        for (i, chunk) in block.chunks_exact(4).enumerate() {
            w[i] = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut h] = *state;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = h
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            h = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        state[0] = state[0].wrapping_add(a);
        state[1] = state[1].wrapping_add(b);
        state[2] = state[2].wrapping_add(c);
        state[3] = state[3].wrapping_add(d);
        state[4] = state[4].wrapping_add(e);
        state[5] = state[5].wrapping_add(f);
        state[6] = state[6].wrapping_add(g);
        state[7] = state[7].wrapping_add(h);
    };

    let mut chunks = data.chunks_exact(64);
    for chunk in &mut chunks {
        let block: &[u8; 64] = chunk.try_into().unwrap();
        process_block(&mut state, block);
    }

    let rem = chunks.remainder();
    let bit_len = (data.len() as u64) * 8;
    let mut tail = [0u8; 128];
    tail[..rem.len()].copy_from_slice(rem);
    tail[rem.len()] = 0x80;
    let total_tail = if rem.len() < 56 { 64 } else { 128 };
    tail[total_tail - 8..total_tail].copy_from_slice(&bit_len.to_be_bytes());
    for chunk in tail[..total_tail].chunks_exact(64) {
        let block: &[u8; 64] = chunk.try_into().unwrap();
        process_block(&mut state, block);
    }

    let mut hex = String::with_capacity(64);
    for word in state {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{word:08x}");
    }
    hex
}

fn verify_file_sha256(file_path: &Path, expected_hex: &str) -> Result<(), String> {
    let bytes = fs::read(file_path)
        .map_err(|e| format!("failed to read {}: {e}", file_path.display()))?;
    let actual_hex = sha256_hex(&bytes);
    if actual_hex == expected_hex {
        Ok(())
    } else {
        Err(format!(
            "SHA-256 mismatch for {}: expected {expected_hex}, got {actual_hex}",
            file_path.display()
        ))
    }
}

fn curl_download(url: &str, dest: &Path) -> Result<(), String> {
    let status = Command::new("curl")
        .args(["-fsSL", "--retry", "3", "-o"])
        .arg(dest)
        .arg(url)
        .status()
        .map_err(|e| format!("failed to execute curl for {url}: {e}"))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("curl exited with {status} while fetching {url}"))
    }
}

fn try_fetch_prebuilt(out_dir: &Path, base_url: &str) -> Result<(), String> {
    let final_so = out_dir.join(LIB_FILENAME);
    let cached_sha = out_dir.join(ASSET_SHA256_NAME);

    if final_so.is_file() && cached_sha.is_file() {
        if let Ok(sha_text) = fs::read_to_string(&cached_sha) {
            if let Some(exp) = parse_expected_sha256(&sha_text) {
                if verify_file_sha256(&final_so, &exp).is_ok() {
                    return Ok(());
                }
            }
        }
    }

    let base = base_url.trim_end_matches('/');
    let sha_url = format!("{base}/{ASSET_SHA256_NAME}");
    let so_url = format!("{base}/{ASSET_SO_NAME}");
    let tmp_sha = out_dir.join(format!("{ASSET_SHA256_NAME}.tmp"));
    let tmp_so = out_dir.join(format!("{ASSET_SO_NAME}.tmp"));

    let _ = fs::remove_file(&tmp_sha);
    let _ = fs::remove_file(&tmp_so);

    curl_download(&sha_url, &tmp_sha)?;
    let sha_text = fs::read_to_string(&tmp_sha)
        .map_err(|e| format!("failed reading downloaded {}: {e}", tmp_sha.display()))?;
    let expected_hex = parse_expected_sha256(&sha_text).ok_or_else(|| {
        let _ = fs::remove_file(&tmp_sha);
        format!("malformed SHA-256 digest in {sha_url}")
    })?;

    curl_download(&so_url, &tmp_so)?;
    if let Err(err) = verify_file_sha256(&tmp_so, &expected_hex) {
        let _ = fs::remove_file(&tmp_so);
        let _ = fs::remove_file(&tmp_sha);
        return Err(err);
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp_so, fs::Permissions::from_mode(0o755));
    }

    fs::rename(&tmp_so, &final_so)
        .map_err(|e| format!("failed renaming {} -> {}: {e}", tmp_so.display(), final_so.display()))?;
    fs::rename(&tmp_sha, &cached_sha).map_err(|e| {
        format!(
            "failed renaming {} -> {}: {e}",
            tmp_sha.display(),
            cached_sha.display()
        )
    })?;
    Ok(())
}

fn main() {
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );

    println!("cargo:rerun-if-env-changed=RATTLE_JSON_LIB_DIR");
    println!("cargo:rerun-if-env-changed=RATTLE_JSON_NO_DOWNLOAD");
    println!("cargo:rerun-if-env-changed=RATTLE_JSON_RELEASE_BASE_URL");

    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo_lib_dir = manifest_dir.join("../../build/lib");
    let repo_so = repo_lib_dir.join(LIB_FILENAME);
    println!("cargo:rerun-if-changed={}", repo_so.display());

    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    let target_arch = env::var("CARGO_CFG_TARGET_ARCH").unwrap_or_default();

    // 1. Check explicit RATTLE_JSON_LIB_DIR override first.
    if let Some(custom_dir) = env::var_os("RATTLE_JSON_LIB_DIR").filter(|v| !v.is_empty()) {
        let dir = PathBuf::from(custom_dir);
        let so_path = dir.join(LIB_FILENAME);
        println!("cargo:rerun-if-changed={}", so_path.display());
        if so_path.is_file() {
            emit_link_directives(&dir);
            return;
        }
        println!(
            "cargo:warning=RATTLE_JSON_LIB_DIR={} does not contain {LIB_FILENAME}",
            dir.display()
        );
    }

    // 2. Check local workspace build output `../../build/lib/librattle_json.so`.
    if repo_so.is_file() {
        emit_link_directives(&repo_lib_dir);
        return;
    }

    // 3. On x86-64 Linux, auto-download and SHA-256-verify the prebuilt `ffi-latest` release `.so`.
    if target_os == "linux" && target_arch == "x86_64" {
        let no_download = env::var("RATTLE_JSON_NO_DOWNLOAD")
            .map(|v| {
                let t = v.trim();
                !t.is_empty() && t != "0" && !t.eq_ignore_ascii_case("false")
            })
            .unwrap_or(false);

        if !no_download {
            let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
            let base_url = env::var("RATTLE_JSON_RELEASE_BASE_URL")
                .ok()
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| DEFAULT_RELEASE_BASE_URL.to_string());

            match try_fetch_prebuilt(&out_dir, &base_url) {
                Ok(()) => {
                    emit_link_directives(&out_dir);
                    return;
                }
                Err(err) => {
                    if err.contains("SHA-256 mismatch") {
                        panic!("rattle-json prebuilt verification failed: {err}");
                    }
                    println!(
                        "cargo:warning=Could not auto-fetch prebuilt {ASSET_SO_NAME} ({err}). \
                         Build locally with `./scripts/build_ffi_lib.sh` or set `RATTLE_JSON_LIB_DIR`."
                    );
                }
            }
        } else {
            println!(
                "cargo:warning=RATTLE_JSON_NO_DOWNLOAD is set and {} was not found. \
                 Run `./scripts/build_ffi_lib.sh` or set `RATTLE_JSON_LIB_DIR`.",
                repo_so.display()
            );
        }
    } else {
        println!(
            "cargo:warning=rattle-json targets x86_64-unknown-linux-gnu (`librattle_json.so` is \
             x86-64-v3 AVX2 ELF); current target is {target_arch}-{target_os}. On macOS arm64, \
             build/run inside an x86-64 Linux container (`docker run --platform=linux/amd64 ...`) \
             or on an x86-64 Linux host via `./scripts/build_ffi_lib.sh`."
        );
    }

    // Fallback link directives so Cargo surfaces a standard linker diagnostic if still missing.
    emit_link_directives(&repo_lib_dir);
}
