use crate::backend::instance::bedrock_fixups::ensure_bedrock_online_fixups;
use crate::backend::instance::manager::{BedrockChannel, Instance};
use crate::backend::runtime::bedrock::{
    instance_prefix_dir, resolve_bedrock_runtime, shared_prefix_dir, BedrockRuntime,
    BedrockRuntimeKind,
};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

#[derive(Debug, Clone)]
pub struct BedrockLaunchOptions {
    pub bedrock_data_dir: PathBuf,
    pub global_runtime_override: Option<PathBuf>,
    pub preauth_device_path: Option<PathBuf>,
    pub msa_refresh_token: Option<String>,
}

/// Locates `Minecraft.Windows.exe` inside a GDK game directory (checking root and `Content/`).
pub fn find_bedrock_executable(game_dir: &Path) -> Option<PathBuf> {
    let candidates = [
        game_dir.join("Minecraft.Windows.exe"),
        game_dir.join("Content").join("Minecraft.Windows.exe"),
    ];
    candidates.into_iter().find(|p| p.is_file())
}

/// Resolves the shared version directory (`<bedrock_data_dir>/versions/<channel>-<version>`).
pub fn shared_version_dir(
    bedrock_data_dir: &Path,
    channel: BedrockChannel,
    version: &str,
) -> PathBuf {
    let channel_prefix = match channel {
        BedrockChannel::Stable => "stable",
        BedrockChannel::Preview => "preview",
    };
    bedrock_data_dir
        .join("versions")
        .join(format!("{}-{}", channel_prefix, version))
}

/// Resolves the GDK executable path for a Bedrock instance.
pub fn resolve_instance_game_executable(
    instance: &Instance,
    bedrock_data_dir: &Path,
) -> Option<PathBuf> {
    if let Some(ref custom_dir) = instance.bedrock_game_dir {
        if let Some(exe) = find_bedrock_executable(custom_dir) {
            return Some(exe);
        }
    }
    let channel = instance.bedrock_channel.unwrap_or(BedrockChannel::Stable);
    let version = instance.minecraft_version.as_deref().unwrap_or("latest");
    let ver_dir = shared_version_dir(bedrock_data_dir, channel, version);
    find_bedrock_executable(&ver_dir)
}

/// Links `<instance.path>/data` into the Wine/Proton prefix's Bedrock `com.mojang` path
/// so each Bedrock instance keeps isolated worlds, packs, and settings even with a shared prefix.
pub fn link_isolated_user_data(
    instance_data_dir: &Path,
    prefix_dir: &Path,
    kind: BedrockRuntimeKind,
) -> Result<(), String> {
    fs::create_dir_all(instance_data_dir)
        .map_err(|e| format!("Failed to create Bedrock instance data dir: {}", e))?;

    // Proton stores the Wine prefix inside `<compat_data>/pfx`, while standalone Wine uses `<prefix>` directly.
    let wine_pfx = match kind {
        BedrockRuntimeKind::Proton => prefix_dir.join("pfx"),
        BedrockRuntimeKind::Wine => prefix_dir.to_path_buf(),
    };

    let mut user_names = match kind {
        BedrockRuntimeKind::Proton => {
            let mut names = vec!["steamuser".to_string()];
            if let Ok(host_user) = std::env::var("USER") {
                if !host_user.is_empty() && host_user != "steamuser" {
                    names.push(host_user);
                }
            }
            names
        }
        BedrockRuntimeKind::Wine => {
            vec![std::env::var("USER").unwrap_or_else(|_| "user".to_string())]
        }
    };
    user_names.dedup();

    for user_name in user_names {
        // Modern GDK Bedrock stores user data under AppData/Roaming/Minecraft Bedrock/Users/Shared/games/com.mojang
        let games_dir = wine_pfx
            .join("drive_c/users")
            .join(&user_name)
            .join("AppData/Roaming/Minecraft Bedrock/Users/Shared/games");

        fs::create_dir_all(&games_dir)
            .map_err(|e| format!("Failed to create Bedrock games directory in prefix: {}", e))?;

        let target_link = games_dir.join("com.mojang");

        #[cfg(unix)]
        {
            if target_link.symlink_metadata().is_ok() {
                if target_link.is_symlink() {
                    let _ = fs::remove_file(&target_link);
                } else if target_link.is_dir() {
                    // Preserve any existing real directory by backing it up once
                    let backup = games_dir.join("com.mojang.obelisk_backup");
                    if !backup.exists() {
                        let _ = fs::rename(&target_link, &backup);
                    } else {
                        let _ = fs::remove_dir_all(&target_link);
                    }
                }
            }
            std::os::unix::fs::symlink(instance_data_dir, &target_link).map_err(|e| {
                format!(
                    "Failed to symlink isolated Bedrock data {:?} -> {:?}: {}",
                    instance_data_dir, target_link, e
                )
            })?;
        }
    }

    Ok(())
}

const BEDROCK_DLL_OVERRIDES: &str =
    "cryptbase=n,b;mscoree,mshtml=;amd_ags_x64=;vrclient=;vrclient_x64=;openvr_api=;wineopenxr=;d3d11=n;dxgi=n;d3d12=n;d3d12core=n";

/// Ensures DXVK (`dxgi.dll`, `d3d11.dll`) and VKD3D-Proton (`d3d12.dll`, `d3d12core.dll`)
/// are installed into the Wine prefix's `system32` and applies required WineGDK registry keys
/// (`ConsoleMode=8`, `IgnoreVersionMismatch=1`, TLS 1.2, WinRT Storage Pickers) once per prefix.
fn ensure_prefix_graphics_and_prereqs(
    runtime: &BedrockRuntime,
    wine_bin: &Path,
    wine_pfx: &Path,
) {
    let sys32 = wine_pfx.join("drive_c/windows/system32");
    let _ = fs::create_dir_all(&sys32);

    // Copy DXVK + VKD3D-Proton DLLs from the GDK-Proton runtime tree into system32 if missing
    let dll_sources = [
        ("files/lib/wine/dxvk/x86_64-windows", "dxgi.dll"),
        ("files/lib/wine/dxvk/x86_64-windows", "d3d11.dll"),
        ("files/lib/wine/vkd3d-proton/x86_64-windows", "d3d12.dll"),
        ("files/lib/wine/vkd3d-proton/x86_64-windows", "d3d12core.dll"),
    ];
    for (rel_dir, dll) in dll_sources {
        let src = runtime.path.join(rel_dir).join(dll);
        let dst = sys32.join(dll);
        if src.is_file() {
            let needs_copy = match (fs::metadata(&src), fs::metadata(&dst)) {
                (Ok(sm), Ok(dm)) => sm.len() != dm.len(),
                (Ok(_), Err(_)) => true,
                _ => false,
            };
            if needs_copy {
                let _ = fs::copy(&src, &dst);
            }
        }
    }

    // Apply required WineGDK registry keys once per prefix
    let marker = wine_pfx.join(".obelisk-winegdk-prereqs-v2");
    if !marker.is_file() {
        let reg_entries = [
            (
                r"HKLM\Software\Microsoft\Windows NT\CurrentVersion\OEM",
                "ConsoleMode",
                "REG_DWORD",
                "8",
            ),
            (
                r"HKLM\Software\Microsoft\GamingServices",
                "IgnoreVersionMismatch",
                "REG_DWORD",
                "1",
            ),
            (
                r"HKLM\Software\Microsoft\Windows\CurrentVersion\Internet Settings\WinHttp",
                "DefaultSecureProtocols",
                "REG_DWORD",
                "2560",
            ),
            (
                r"HKLM\Software\Microsoft\SchannelTLS\Protocols\TLS 1.3\Client",
                "DisabledByDefault",
                "REG_DWORD",
                "1",
            ),
            (
                r"HKLM\Software\Microsoft\WindowsRuntime\ActivatableClassId\Microsoft.Windows.Storage.Pickers.FileOpenPicker",
                "DllPath",
                "REG_SZ",
                r"C:\windows\system32\windows.storage.dll",
            ),
            (
                r"HKLM\Software\Microsoft\WindowsRuntime\ActivatableClassId\Windows.Storage.Pickers.FileSavePicker",
                "DllPath",
                "REG_SZ",
                r"C:\windows\system32\windows.storage.dll",
            ),
        ];
        let mut all_ok = true;
        for (key, val, reg_type, data) in reg_entries {
            let status = Command::new(wine_bin)
                .args(["reg", "add", key, "/v", val, "/t", reg_type, "/d", data, "/f"])
                .env("WINEPREFIX", wine_pfx)
                .env("WINEDEBUG", "-all")
                .env("WINEDLLOVERRIDES", "mscoree,mshtml=")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
            if !status.is_ok_and(|s| s.success()) {
                all_ok = false;
            }
        }
        if all_ok {
            let _ = fs::write(&marker, "ok\n");
        }
    }
}

/// Seeds or clears `HKLM\Software\Wine\WineGDK\RefreshToken` inside the Wine prefix.
fn sync_winegdk_refresh_token(wine_bin: &Path, wine_pfx: &Path, refresh_token: Option<&str>) {
    match refresh_token.filter(|s| !s.trim().is_empty() && !s.contains('\0')) {
        Some(tok) => {
            let _ = Command::new(wine_bin)
                .args([
                    "reg",
                    "add",
                    r"HKLM\Software\Wine\WineGDK",
                    "/v",
                    "RefreshToken",
                    "/t",
                    "REG_SZ",
                    "/d",
                    tok,
                    "/f",
                ])
                .env("WINEPREFIX", wine_pfx)
                .env("WINEDEBUG", "-all")
                .env("WINEDLLOVERRIDES", "mscoree,mshtml=")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        None => {
            if wine_pfx.join("system.reg").is_file() {
                let _ = Command::new(wine_bin)
                    .args([
                        "reg",
                        "delete",
                        r"HKLM\Software\Wine\WineGDK",
                        "/v",
                        "RefreshToken",
                        "/f",
                    ])
                    .env("WINEPREFIX", wine_pfx)
                    .env("WINEDEBUG", "-all")
                    .env("WINEDLLOVERRIDES", "mscoree,mshtml=")
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .status();
            }
        }
    }
}

fn gameinput_redist_installed(wine_pfx: &Path) -> bool {
    let x64 = wine_pfx.join("drive_c/Program Files/Microsoft GameInput/x64");
    x64.join("GameInputRedist.dll").is_file() && x64.join("GameInputRedistService.exe").is_file()
}

/// Extracts and registers Microsoft's native `GameInputRedist.msi` from `<game_dir>/Installers/`
/// into the Wine prefix without invoking `msiexec` (avoiding Wine's builtin `gameinput.dll`,
/// which breaks mouse capture and clicking in Bedrock).
fn ensure_gameinput_redist(game_dir: &Path, wine_bin: &Path, wine_pfx: &Path) -> bool {
    let marker = wine_pfx.join(".obelisk-gameinput-v1");
    if gameinput_redist_installed(wine_pfx) && marker.is_file() {
        return true;
    }

    let msi_candidates = [
        game_dir.join("Installers/GameInputRedist.msi"),
        game_dir
            .parent()
            .unwrap_or(game_dir)
            .join("Installers/GameInputRedist.msi"),
    ];
    let Some(msi_path) = msi_candidates.into_iter().find(|p| p.is_file()) else {
        return gameinput_redist_installed(wine_pfx);
    };

    if !gameinput_redist_installed(wine_pfx) {
        let py_extract = r#"
import pathlib, struct, sys, zlib

msi_path = pathlib.Path(sys.argv[1])
pfx = pathlib.Path(sys.argv[2])
msi = msi_path.read_bytes()
if msi[:8] != bytes.fromhex("d0cf11e0a1b11ae1"):
    sys.exit("not an OLE MSI file")

u = struct.unpack_from
ssz = 1 << u("<H", msi, 0x1e)[0]
mssz = 1 << u("<H", msi, 0x20)[0]
dir0 = u("<I", msi, 0x30)[0]
minicut = u("<I", msi, 0x38)[0]
minifat0 = u("<I", msi, 0x3c)[0]
difat0, ndifat = u("<I", msi, 0x44)[0], u("<I", msi, 0x48)[0]
FREE, ENDC = 0xFFFFFFFF, 0xFFFFFFFE
sect = lambda n: msi[(n + 1) * ssz:(n + 2) * ssz]
difat = list(u("<109I", msi, 0x4c))
nxt = difat0
for _ in range(ndifat):
    if nxt in (FREE, ENDC):
        break
    vals = list(u(f"<{ssz // 4}I", sect(nxt), 0))
    difat += vals[:-1]
    nxt = vals[-1]
fat = []
for fs in (d for d in difat if d != FREE):
    fat += list(u(f"<{ssz // 4}I", sect(fs), 0))

def chain(start):
    out, n, seen = [], start, set()
    while n not in (ENDC, FREE) and n < len(fat) and n not in seen:
        seen.add(n)
        out.append(n)
        n = fat[n]
    return out

rbig = lambda s, sz: b"".join(sect(n) for n in chain(s))[:sz]
dird = rbig(dir0, len(chain(dir0)) * ssz)
ents = []
for i in range(0, len(dird), 128):
    e = dird[i:i + 128]
    if len(e) < 128:
        break
    if u("<H", e, 64)[0]:
        ents.append((e[66], u("<I", e, 116)[0], u("<Q", e, 120)[0]))
root = next((e for e in ents if e[0] == 5), None)
if not root:
    sys.exit("no OLE root stream")
ministream = rbig(root[1], root[2])
mfat = []
for ms in chain(minifat0):
    mfat += list(u(f"<{ssz // 4}I", sect(ms), 0))

def rmini(s, sz):
    out, n, seen = b"", s, set()
    while n not in (ENDC, FREE) and n < len(mfat) and n not in seen:
        seen.add(n)
        out += ministream[n * mssz:(n + 1) * mssz]
        n = mfat[n]
    return out[:sz]

cab = None
for typ, start, size in ents:
    if typ != 2 or size < 4:
        continue
    head = rbig(start, size) if size >= minicut else rmini(start, size)
    if head[:4] == b"MSCF":
        cab = head
        break
if not cab:
    sys.exit("no embedded CAB found in MSI")

coff_files = u("<I", cab, 16)[0]
cfolders, cfiles, flags = u("<HHH", cab, 26)
o, cb_folder, cb_data = 36, 0, 0
if flags & 4:
    cb_header, cb_folder, cb_data = u("<HBB", cab, o)
    o += 4 + cb_header
folders = []
for _ in range(cfolders):
    coff, ndata, _ = u("<IHH", cab, o)
    o += 8 + cb_folder
    folders.append((coff, ndata))
files, p = [], coff_files
for _ in range(cfiles):
    cb, uoff, ifol = u("<IIH", cab, p)
    p += 16
    p = cab.index(b"\x00", p) + 1
    files.append((cb, uoff, ifol))
fdata = []
for coff, ndata in folders:
    q, out, prev = coff, b"", b""
    for _ in range(ndata):
        cb_d = u("<IHH", cab, q)[1]
        q += 8 + cb_data
        blk = cab[q:q + cb_d]
        q += cb_d
        if blk[:2] != b"CK":
            sys.exit("unsupported CAB compression (expected MSZip CK)")
        d = zlib.decompressobj(-15, zdict=prev[-32768:] if prev else b"")
        out += d.decompress(blk[2:]) + d.flush()
        prev = out
    fdata.append(out)

def pe_kind(data):
    if data[:2] != b"MZ" or len(data) < 0x40:
        return None
    pe = u("<I", data, 0x3c)[0]
    if pe + 24 > len(data) or data[pe:pe + 4] != b"PE\0\0":
        return None
    return "dll" if u("<H", data, pe + 22)[0] & 0x2000 else "exe"

payloads = [fdata[ifol][uoff:uoff + cb] for cb, uoff, ifol in files]
dlls = sorted((d for d in payloads if pe_kind(d) == "dll"), key=len, reverse=True)
exes = sorted((d for d in payloads if pe_kind(d) == "exe"), key=len, reverse=True)
if not dlls or not exes:
    sys.exit("missing DLL/EXE payloads in GameInputRedist.msi")

x64 = pfx / "drive_c/Program Files/Microsoft GameInput/x64"
x86 = pfx / "drive_c/Program Files/Microsoft GameInput/x86"
sys32 = pfx / "drive_c/windows/system32"
x64.mkdir(parents=True, exist_ok=True)
sys32.mkdir(parents=True, exist_ok=True)
(x64 / "GameInputRedist.dll").write_bytes(dlls[0])
(sys32 / "GameInputRedist.dll").write_bytes(dlls[0])
(x64 / "GameInputRedistService.exe").write_bytes(exes[0])
if len(dlls) >= 2:
    (x64 / "GameInputBridge.dll").write_bytes(dlls[1])
if len(exes) >= 2:
    (x64 / "GameInputRawInputProxy.exe").write_bytes(exes[1])
if len(dlls) >= 3:
    x86.mkdir(parents=True, exist_ok=True)
    (x86 / "GameInputRedist.dll").write_bytes(dlls[2])
"#;
        let status = Command::new("python3")
            .args(["-c", py_extract])
            .arg(&msi_path)
            .arg(wine_pfx)
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .status();
        if !status.is_ok_and(|s| s.success()) || !gameinput_redist_installed(wine_pfx) {
            return false;
        }
    }

    let redist_dir = r"C:\Program Files\Microsoft GameInput\x64";
    let svc_key = r"HKLM\System\CurrentControlSet\Services\GameInputRedistService";
    let svc_image = format!(r"{}\GameInputRedistService.exe", redist_dir);
    let reg_entries = [
        (r"HKLM\Software\Microsoft\GameInput", "RedistDir", "REG_SZ", redist_dir),
        (
            r"HKLM\Software\Wow6432Node\Microsoft\GameInput",
            "RedistDir",
            "REG_SZ",
            redist_dir,
        ),
        (svc_key, "DisplayName", "REG_SZ", "GameInput Redist Service"),
        (svc_key, "Description", "REG_SZ", "GameInput Redist Service"),
        (svc_key, "ImagePath", "REG_SZ", svc_image.as_str()),
        (svc_key, "ObjectName", "REG_SZ", "LocalSystem"),
        (svc_key, "ErrorControl", "REG_DWORD", "0"),
        (svc_key, "Start", "REG_DWORD", "3"),
        (svc_key, "Type", "REG_DWORD", "16"),
    ];

    let mut all_ok = true;
    for (key, val, ty, data) in reg_entries {
        let status = Command::new(wine_bin)
            .args(["reg", "add", key, "/v", val, "/t", ty, "/d", data, "/f"])
            .env("WINEPREFIX", wine_pfx)
            .env("WINEDEBUG", "-all")
            .env("WINEDLLOVERRIDES", "mscoree,mshtml=")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if !status.is_ok_and(|s| s.success()) {
            all_ok = false;
        }
    }

    let ok = gameinput_redist_installed(wine_pfx);
    if ok && all_ok {
        let _ = fs::write(&marker, "ok\n");
    }
    ok
}

/// Constructs the launch `Command` for running Windows Bedrock GDK via GDK-Proton or WineGDK.
pub fn build_bedrock_command(
    instance: &Instance,
    runtime: &BedrockRuntime,
    exe_path: &Path,
    prefix_dir: &Path,
) -> Command {
    let mut cmd = if instance.feral_gamemode {
        let mut c = Command::new("gamemoderun");
        c.arg(&runtime.executable);
        c
    } else {
        Command::new(&runtime.executable)
    };

    match runtime.kind {
        BedrockRuntimeKind::Proton => {
            cmd.arg("run").arg(exe_path);
            cmd.env("STEAM_COMPAT_DATA_PATH", prefix_dir);
            cmd.env("STEAM_COMPAT_CLIENT_INSTALL_PATH", &runtime.path);
            cmd.env("SteamAppId", "0");
            cmd.env("SteamGameId", "obelisk-bedrock");
        }
        BedrockRuntimeKind::Wine => {
            cmd.arg(exe_path);
            cmd.env("WINEPREFIX", prefix_dir);
        }
    }

    let wine_pfx = if runtime.kind == BedrockRuntimeKind::Proton {
        prefix_dir.join("pfx")
    } else {
        prefix_dir.to_path_buf()
    };
    let mut dll_overrides = BEDROCK_DLL_OVERRIDES.to_string();
    if gameinput_redist_installed(&wine_pfx) {
        dll_overrides.push_str(";gameinput=d");
    }

    // Optimal Linux desktop gaming defaults (esync/fsync + VKD3D-Proton DX12 + suppress popups & AGS/VR crashes)
    cmd.env("WINEESYNC", "1");
    cmd.env("WINEFSYNC", "1");
    cmd.env("WINEDEBUG", "-all");
    cmd.env("WINEDLLOVERRIDES", dll_overrides);
    cmd.env("VKD3D_CONFIG", "force_raw_va_cbv");
    cmd.env("MICROSOFT_WINDOWSAPPRUNTIME_BOOTSTRAP_INITIALIZE_SHOWUI", "0");
    cmd.env("MICROSOFT_WINDOWSAPPRUNTIME_BOOTSTRAP_INITIALIZE_FAILFAST", "0");
    cmd.env("MICROSOFT_WINDOWSAPPRUNTIME_DEPLOYMENT_INITIALIZE_ONERRORSHOWUI", "0");
    cmd.env_remove("GNUTLS_SYSTEM_PRIORITY_FILE");
    cmd.env_remove("GNUTLS_SYSTEM_PRIORITY_FAIL_ON_INVALID");

    if instance.discrete_gpu {
        cmd.env("DRI_PRIME", "1");
        cmd.env("__NV_PRIME_RENDER_OFFLOAD", "1");
        cmd.env("__GLX_VENDOR_LIBRARY_NAME", "nvidia");
        cmd.env("__VK_LAYER_NV_optimus", "NVIDIA_only");
        cmd.env("PROTON_ENABLE_NVAPI", "1");
    }

    if instance.use_wayland {
        cmd.env("PROTON_ENABLE_WAYLAND", "1");
    }

    if let Some(parent) = exe_path.parent() {
        cmd.current_dir(parent);
    }

    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd
}

/// Returns true if `Minecraft.Windows.exe` is an encrypted Xodus/MSIXVC build
/// (indicated by `.xodus-streaming.msixvc` alongside the game or a non-`MZ` header).
pub fn is_exe_encrypted(exe_path: &Path) -> bool {
    if let Some(dir) = exe_path.parent() {
        if dir.join(".xodus-streaming.msixvc").is_file() {
            return true;
        }
        if let Some(parent) = dir.parent() {
            if parent.join(".xodus-streaming.msixvc").is_file() {
                return true;
            }
        }
    }
    let mut buf = [0u8; 2];
    if let Ok(mut f) = fs::File::open(exe_path) {
        use std::io::Read;
        if f.read_exact(&mut buf).is_ok() {
            return &buf != b"MZ";
        }
    }
    false
}

/// Resolves the direct `files/bin/wine` binary inside a Proton tree if available,
/// avoiding Proton's `lsteamclient` (`steamclient_init` 0xBEEF crash on non-Steam GDK games).
fn resolve_direct_wine(runtime: &BedrockRuntime) -> Option<PathBuf> {
    if runtime.kind == BedrockRuntimeKind::Wine {
        return Some(runtime.executable.clone());
    }
    for rel in ["files/bin/wine", "files/bin/wine64"] {
        let cand = runtime.path.join(rel);
        if cand.is_file() {
            return Some(cand);
        }
    }
    None
}

/// Launches a Bedrock Edition (Windows GDK) instance via GDK-Proton / WineGDK.
/// If the GDK executable is encrypted on disk (downloaded via Microsoft Store / Xodus),
/// wraps execution with `xodus-cli run` so Xodus decrypts the binary on the fly.
pub fn launch_bedrock_instance(
    instance: &Instance,
    options: &BedrockLaunchOptions,
) -> Result<Child, String> {
    let runtime = resolve_bedrock_runtime(
        instance.bedrock_runtime_override.as_deref(),
        options.global_runtime_override.as_deref(),
        &options.bedrock_data_dir,
    )
    .ok_or_else(|| {
        "No GDK-Proton or WineGDK runtime found. Download GDK-Proton in Settings or set a custom runtime path.".to_string()
    })?;

    let exe_path = resolve_instance_game_executable(instance, &options.bedrock_data_dir).ok_or_else(|| {
        format!(
            "Bedrock game files (Minecraft.Windows.exe) not found for version '{}'. Download Bedrock or import a local GDK folder.",
            instance.minecraft_version.as_deref().unwrap_or("latest")
        )
    })?;

    let prefix_dir = if instance.use_isolated_prefix {
        instance_prefix_dir(&instance.path)
    } else {
        shared_prefix_dir(&options.bedrock_data_dir)
    };
    fs::create_dir_all(&prefix_dir)
        .map_err(|e| format!("Failed to create Bedrock prefix directory: {}", e))?;

    let instance_data_dir = instance.path.join("data");
    link_isolated_user_data(&instance_data_dir, &prefix_dir, runtime.kind)?;

    let game_root = exe_path
        .parent()
        .and_then(|p| {
            if p.file_name().is_some_and(|n| n == "Content") {
                p.parent()
            } else {
                Some(p)
            }
        })
        .unwrap_or(exe_path.parent().unwrap_or(&instance.path));

    let wine_pfx = if runtime.kind == BedrockRuntimeKind::Proton {
        prefix_dir.join("pfx")
    } else {
        prefix_dir.clone()
    };
    let has_native_gameinput = if let Some(direct_wine) = resolve_direct_wine(&runtime) {
        ensure_prefix_graphics_and_prereqs(&runtime, &direct_wine, &wine_pfx);
        let fixup_warnings = ensure_bedrock_online_fixups(
            game_root,
            &options.bedrock_data_dir,
            &runtime,
            &wine_pfx,
        );
        for w in fixup_warnings {
            eprintln!("Bedrock online fixup warning: {}", w);
        }
        sync_winegdk_refresh_token(&direct_wine, &wine_pfx, options.msa_refresh_token.as_deref());
        ensure_gameinput_redist(game_root, &direct_wine, &wine_pfx)
    } else {
        let fixup_warnings = ensure_bedrock_online_fixups(
            game_root,
            &options.bedrock_data_dir,
            &runtime,
            &wine_pfx,
        );
        for w in fixup_warnings {
            eprintln!("Bedrock online fixup warning: {}", w);
        }
        gameinput_redist_installed(&wine_pfx)
    };

    let preauth_win_path: Option<String> = options
        .preauth_device_path
        .as_ref()
        .filter(|p| p.is_file())
        .map(|p| format!("Z:{}", p.to_string_lossy().replace('/', "\\")));

    let mut dll_overrides = BEDROCK_DLL_OVERRIDES.to_string();
    if has_native_gameinput {
        dll_overrides.push_str(";gameinput=d");
    }

    if is_exe_encrypted(&exe_path) {
        let xodus_bin = crate::backend::download::sources::bedrock::find_xodus_cli(
            &options.bedrock_data_dir,
        )
        .ok_or_else(|| {
            "Minecraft.Windows.exe is encrypted, but xodus-cli was not found to decrypt it on launch."
                .to_string()
        })?;
        let xhome =
            crate::backend::download::sources::bedrock::xodus_home_dir(&options.bedrock_data_dir);

        // Build a self-contained Python 3 wrapper invoked by `xodus-cli run <game_dir> <wrapper>`.
        // `xodus-cli run` passes decrypted executable FDs via `WINE_DLL_FILE_MAP="<fd>:<nt_name>"`.
        // We stage each FD into `/dev/shm/obelisk-bedrock`, rewrite `WINE_DLL_FILE_MAP` to the
        // staged paths, restore the real user `$HOME` / `XDG_*` env vars, and exec GDK-Proton.
        let wrapper_path = instance.path.join(".obelisk-xodus-launch.py");
        let real_home = std::env::var("HOME").unwrap_or_default();
        let real_xdg_data = std::env::var("XDG_DATA_HOME").ok();
        let real_xdg_config = std::env::var("XDG_CONFIG_HOME").ok();

        let mut argv: Vec<String> = Vec::new();
        if instance.feral_gamemode {
            argv.push("gamemoderun".to_string());
        }

        // Prefer direct `files/bin/wine` over `proton run` so `lsteamclient` does not crash in steamclient_init
        let (use_direct_wine, effective_prefix) = if let Some(wine_bin) = resolve_direct_wine(&runtime) {
            argv.push(wine_bin.to_string_lossy().to_string());
            let pfx = if runtime.kind == BedrockRuntimeKind::Proton {
                prefix_dir.join("pfx")
            } else {
                prefix_dir.clone()
            };
            (true, pfx)
        } else {
            argv.push(runtime.executable.to_string_lossy().to_string());
            if runtime.kind == BedrockRuntimeKind::Proton {
                argv.push("run".to_string());
            }
            (false, prefix_dir.clone())
        };

        let argv_json = serde_json::to_string(&argv).unwrap_or_else(|_| "[]".to_string());
        let prefix_str =
            serde_json::to_string(&effective_prefix.to_string_lossy()).unwrap_or_default();
        let runtime_root_str =
            serde_json::to_string(&runtime.path.to_string_lossy()).unwrap_or_default();
        let is_proton = if !use_direct_wine && runtime.kind == BedrockRuntimeKind::Proton {
            "True"
        } else {
            "False"
        };
        let real_home_json = serde_json::to_string(&real_home).unwrap_or_default();
        let real_xdg_data_json = serde_json::to_string(&real_xdg_data).unwrap_or_else(|_| "null".to_string());
        let real_xdg_config_json = serde_json::to_string(&real_xdg_config).unwrap_or_else(|_| "null".to_string());
        let discrete_gpu = if instance.discrete_gpu { "True" } else { "False" };
        let use_wayland = if instance.use_wayland { "True" } else { "False" };
        let dll_overrides_json = serde_json::to_string(&dll_overrides).unwrap_or_default();
        let preauth_win_path_json =
            serde_json::to_string(&preauth_win_path).unwrap_or_else(|_| "null".to_string());

        let script = format!(
            r#"#!/usr/bin/env python3
import json, os, shutil, struct, sys, tempfile, time

ARGV = json.loads({argv_json:?})
PREFIX = {prefix_str}
RUNTIME_ROOT = {runtime_root_str}
IS_PROTON = {is_proton}
REAL_HOME = {real_home_json}
REAL_XDG_DATA = json.loads({real_xdg_data_json:?})
REAL_XDG_CONFIG = json.loads({real_xdg_config_json:?})
DISCRETE_GPU = {discrete_gpu}
USE_WAYLAND = {use_wayland}
DLL_OVERRIDES = {dll_overrides_json}
PREAUTH_DEVICE = json.loads({preauth_win_path_json:?})

def raise_stack_reserve(path, target=0x1000000):
    try:
        with open(path, "r+b") as f:
            if f.read(2) != b"MZ":
                return
            f.seek(0x3C)
            pe_off = struct.unpack("<I", f.read(4))[0]
            f.seek(pe_off)
            if f.read(4) != b"PE\x00\x00":
                return
            opt_off = pe_off + 24
            f.seek(opt_off)
            magic = struct.unpack("<H", f.read(2))[0]
            if magic == 0x20B:  # PE32+
                f.seek(opt_off + 72)
                cur = struct.unpack("<Q", f.read(8))[0]
                if cur < target:
                    f.seek(opt_off + 72)
                    f.write(struct.pack("<Q", target))
    except Exception:
        pass

STAGE_DIR = os.path.join("/dev/shm" if os.path.isdir("/dev/shm") else tempfile.gettempdir(), "obelisk-bedrock")
os.makedirs(STAGE_DIR, mode=0o700, exist_ok=True)

# Sweep old staged files (> 60s)
now = time.time()
for fname in os.listdir(STAGE_DIR):
    fpath = os.path.join(STAGE_DIR, fname)
    try:
        if os.path.isfile(fpath) and now - os.path.getmtime(fpath) > 60:
            os.unlink(fpath)
    except OSError:
        pass

entries = []
for entry in (os.environ.get("WINE_DLL_FILE_MAP") or "").split("|"):
    fd_text, _, mapped = entry.partition(":")
    if fd_text.isdigit() and mapped:
        entries.append((int(fd_text), mapped))

target = next((e for e in entries if e[1].lower().rsplit("\\", 1)[-1] == "minecraft.windows.exe"), None)
nt_name = target[1] if target else (sys.argv[1] if len(sys.argv) > 1 else None)
if not nt_name:
    sys.exit("obelisk: no NT executable name was passed by xodus-cli run")

staged = {{}}
try:
    for fd_num, mapped in entries:
        h, path = tempfile.mkstemp(prefix="obelisk-", dir=STAGE_DIR)
        try:
            os.fchmod(h, 0o600)
            os.lseek(fd_num, 0, os.SEEK_SET)
            with open(fd_num, "rb", closefd=False) as src, open(h, "wb", closefd=False) as dst:
                shutil.copyfileobj(src, dst, length=1 << 22)
        finally:
            os.close(h)
        staged[mapped] = path
except OSError as exc:
    for p in staged.values():
        try:
            os.unlink(p)
        except OSError:
            pass
    sys.exit(f"obelisk: failed to stage decrypted executable: {{exc}}")

if nt_name in staged:
    raise_stack_reserve(staged[nt_name])

if staged:
    os.environ["WINE_DLL_FILE_MAP"] = "|".join(f"{{p}}:{{m}}" for m, p in staged.items())

# Restore real user HOME and XDG paths so Wine/Proton does not inherit xodus_home
if REAL_HOME:
    os.environ["HOME"] = REAL_HOME
if REAL_XDG_DATA is None:
    os.environ.pop("XDG_DATA_HOME", None)
else:
    os.environ["XDG_DATA_HOME"] = REAL_XDG_DATA
if REAL_XDG_CONFIG is None:
    os.environ.pop("XDG_CONFIG_HOME", None)
else:
    os.environ["XDG_CONFIG_HOME"] = REAL_XDG_CONFIG

os.environ["WINEESYNC"] = "1"
os.environ["WINEFSYNC"] = "1"
os.environ["WINEDEBUG"] = "-all"
os.environ["WINEDLLOVERRIDES"] = DLL_OVERRIDES
os.environ["VKD3D_CONFIG"] = "force_raw_va_cbv"
os.environ["MICROSOFT_WINDOWSAPPRUNTIME_BOOTSTRAP_INITIALIZE_SHOWUI"] = "0"
os.environ["MICROSOFT_WINDOWSAPPRUNTIME_BOOTSTRAP_INITIALIZE_FAILFAST"] = "0"
os.environ["MICROSOFT_WINDOWSAPPRUNTIME_DEPLOYMENT_INITIALIZE_ONERRORSHOWUI"] = "0"
os.environ.pop("GNUTLS_SYSTEM_PRIORITY_FILE", None)
os.environ.pop("GNUTLS_SYSTEM_PRIORITY_FAIL_ON_INVALID", None)
if PREAUTH_DEVICE:
    os.environ["WINEGDK_PREAUTH_DEVICE"] = PREAUTH_DEVICE
else:
    os.environ.pop("WINEGDK_PREAUTH_DEVICE", None)
if IS_PROTON:
    os.environ["STEAM_COMPAT_DATA_PATH"] = PREFIX
    os.environ["STEAM_COMPAT_CLIENT_INSTALL_PATH"] = RUNTIME_ROOT
    os.environ["SteamAppId"] = "0"
    os.environ["SteamGameId"] = "obelisk-bedrock"
else:
    os.environ["WINEPREFIX"] = PREFIX
    wine_lib64 = os.path.join(RUNTIME_ROOT, "files", "lib64")
    wine_lib = os.path.join(RUNTIME_ROOT, "files", "lib")
    extra_libs = [p for p in (wine_lib64, wine_lib) if os.path.isdir(p)]
    if extra_libs:
        cur_ld = os.environ.get("LD_LIBRARY_PATH", "")
        os.environ["LD_LIBRARY_PATH"] = ":".join(extra_libs + ([cur_ld] if cur_ld else []))

if DISCRETE_GPU:
    os.environ["DRI_PRIME"] = "1"
    os.environ["__NV_PRIME_RENDER_OFFLOAD"] = "1"
    os.environ["__GLX_VENDOR_LIBRARY_NAME"] = "nvidia"
    os.environ["__VK_LAYER_NV_optimus"] = "NVIDIA_only"
    os.environ["PROTON_ENABLE_NVAPI"] = "1"
if USE_WAYLAND:
    os.environ["PROTON_ENABLE_WAYLAND"] = "1"

os.execvp(ARGV[0], ARGV + [nt_name])
"#
        );
        fs::write(&wrapper_path, script)
            .map_err(|e| format!("Failed to write Xodus launch wrapper: {}", e))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(&wrapper_path, fs::Permissions::from_mode(0o755));
        }

        let mut cmd = Command::new(&xodus_bin);
        cmd.arg("run")
            .arg(game_root)
            .arg(&wrapper_path)
            .env("HOME", &xhome)
            .env("XDG_DATA_HOME", xhome.join(".local/share"))
            .env("XDG_CONFIG_HOME", xhome.join(".config"))
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        return cmd.spawn().map_err(|e| {
            format!(
                "Failed to spawn xodus-cli run ({:?}): {}",
                xodus_bin, e
            )
        });
    }

    let mut cmd = build_bedrock_command(instance, &runtime, &exe_path, &prefix_dir);
    if let Some(ref preauth) = preauth_win_path {
        cmd.env("WINEGDK_PREAUTH_DEVICE", preauth);
    } else {
        cmd.env_remove("WINEGDK_PREAUTH_DEVICE");
    }
    cmd.spawn()
        .map_err(|e| format!("Failed to spawn Bedrock runtime ({:?}): {}", runtime.executable, e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::instance::manager::InstanceEdition;
    use crate::backend::runtime::bedrock::BedrockRuntimeSource;

    fn mock_bedrock_instance(path: PathBuf) -> Instance {
        Instance {
            name: "Test Bedrock".to_string(),
            path: path.clone(),
            edition: InstanceEdition::Bedrock,
            bedrock_channel: Some(BedrockChannel::Stable),
            bedrock_runtime_override: None,
            bedrock_game_dir: None,
            use_isolated_prefix: false,
            icon_key: None,
            total_time_played: 0,
            last_launched: None,
            minecraft_version: Some("1.21.120".to_string()),
            mod_loader: Some("Stable".to_string()),
            components: Vec::new(),
            mods: Vec::new(),
            resource_packs: Vec::new(),
            shader_packs: Vec::new(),
            worlds: Vec::new(),
            screenshot_count: 0,
            java_path: None,
            minecraft_dir: path.join("data"),
            has_mismatch: false,
            feral_gamemode: true,
            discrete_gpu: true,
            zink_vulkan: false,
            use_wayland: true,
            id: "test-bedrock-id".to_string(),
        }
    }

    #[test]
    fn test_find_bedrock_executable_in_content_subdir() {
        let tmp = std::env::temp_dir().join(format!(
            "obelisk_bedrock_exe_test_{}",
            uuid::Uuid::new_v4()
        ));
        let content_dir = tmp.join("Content");
        fs::create_dir_all(&content_dir).unwrap();
        let exe = content_dir.join("Minecraft.Windows.exe");
        fs::write(&exe, b"MZ").unwrap();

        assert_eq!(find_bedrock_executable(&tmp), Some(exe));
        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_link_isolated_user_data_creates_symlink() {
        let tmp = std::env::temp_dir().join(format!(
            "obelisk_bedrock_link_test_{}",
            uuid::Uuid::new_v4()
        ));
        let data_dir = tmp.join("inst/data");
        let prefix_dir = tmp.join("prefix");

        link_isolated_user_data(&data_dir, &prefix_dir, BedrockRuntimeKind::Proton).unwrap();

        let expected_link = prefix_dir
            .join("pfx/drive_c/users/steamuser/AppData/Roaming/Minecraft Bedrock/Users/Shared/games/com.mojang");
        assert!(expected_link.is_symlink());
        assert_eq!(fs::read_link(&expected_link).unwrap(), data_dir);

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_build_bedrock_command_proton_with_gamemode() {
        let inst = mock_bedrock_instance(PathBuf::from("/tmp/inst"));
        let runtime = BedrockRuntime {
            name: "GDK-Proton".to_string(),
            path: PathBuf::from("/opt/gdk-proton"),
            executable: PathBuf::from("/opt/gdk-proton/proton"),
            kind: BedrockRuntimeKind::Proton,
            version: "1.0".to_string(),
            source: BedrockRuntimeSource::Managed,
        };
        let cmd = build_bedrock_command(
            &inst,
            &runtime,
            Path::new("/tmp/game/Minecraft.Windows.exe"),
            Path::new("/tmp/prefix"),
        );
        assert_eq!(cmd.get_program(), "gamemoderun");
        let args: Vec<_> = cmd.get_args().collect();
        assert_eq!(
            args,
            vec!["/opt/gdk-proton/proton", "run", "/tmp/game/Minecraft.Windows.exe"]
        );
    }
}
