# macos-vm

A small Rust manager for macOS guests on Windows. It does two things:

1. **Open a VM in a window.** It builds the same QEMU command line as the
   existing Weims manager, so the pinned QEMU + reims-vgpu runtime draws the
   guest in its own window.
2. **Run tests inside the guest.** It starts the VM when needed, copies a
   project folder over SSH, runs a command in that folder, and returns the exit
   code. Ports listed in the profile are forwarded to `127.0.0.1`, so a test
   server inside the guest is reachable from the host.

It is intentionally small: it does not rebuild QEMU or reims-vgpu, and it does
not implement Guest Tools (clipboard, file paste, shared folders).

## Requirements

- Windows 10/11 x64 with WHPX, a Vulkan 1.3 driver, and the WebView2 Runtime
  (installed by default on Windows 11 and current Windows 10).
- An existing Weims runtime (QEMU with `reims-graphics-pci`, `reims-util`,
  firmware, drivers, OpenCore image, driver ROM). The Runtime section of the
  original project builds it; the app detects one under `%LOCALAPPDATA%\Weims`.
- A macOS guest with **Remote Login** enabled and an SSH key installed for the
  profile user. Project injection and test commands use the host `ssh` and
  `scp` clients.
- For a marketplace install: network access to Apple's recovery servers and
  enough free disk for the recovery image and the selected qcow2 size.

## Build

```powershell
cargo build --release
```

The binary is `target\release\macos-vm.exe`.

## Commands

```powershell
# Create a profile. Default paths live under the VM folder; override them.
macos-vm init --dir D:\VMs\Tahoe --name "macOS Tahoe" `
  --qemu D:\weims\runtime\qemu\qemu-system-x86_64.exe `
  --bios D:\weims\runtime\qemu\bios `
  --runtime-bin D:\weims\runtime\bin `
  --disk D:\VMs\Tahoe\disk.qcow2 `
  --opencore D:\VMs\Tahoe\OpenCore.img `
  --firmware-code D:\VMs\Tahoe\OVMF_CODE.fd `
  --firmware-vars D:\VMs\Tahoe\OVMF_VARS.fd `
  --rom D:\VMs\Tahoe\reims.rom `
  --ssh-user macos --ssh-key C:\Users\me\.ssh\id_ed25519

macos-vm doctor --config D:\VMs\Tahoe\state\config.json
macos-vm start  --config D:\VMs\Tahoe\state\config.json
macos-vm status --config D:\VMs\Tahoe\state\config.json
macos-vm stop   --config D:\VMs\Tahoe\state\config.json          # asked macOS to shut down
macos-vm stop   --config D:\VMs\Tahoe\state\config.json --force  # quit QEMU now

# Inject .\my-project and run its tests in the guest.
macos-vm test --config D:\VMs\Tahoe\state\config.json `
  --project .\my-project --command "npm test"
```

Forward more ports by adding them to `hostfwd` in `state/config.json`:

```json
"hostfwd": ["3000:3000", "5432:5432"]
```

Then `http://127.0.0.1:3000` on the host reaches port 3000 in the guest while
the VM runs.

## App

```powershell
cargo run
# or, with a workspace folder for the app's own settings
cargo run -- ui --dir D:\macos-vm
```

`macos-vm` without a subcommand opens the desktop app. It is a native window
(WebView2) in the dark, compact OpenCode Desktop style used by Autark.

- The first run asks for the VM root and finds an existing Weims runtime under
  `%LOCALAPPDATA%\Weims`, the current directory, or the executable directory.
  Saving the runtime copies it into `<VM root>/.runtime`; the source is preserved.
  An existing destination is never overwritten.
- Each installed VM lives in its own folder under the VM root. One macOS
  version can be installed any number of times under different VM names.
  Existing `state/config.json` profiles are discovered automatically, with no
  manual re-entry of their disk or firmware paths. Other folders directly under
  the root appear as unconfigured VMs. Register
  one by entering its missing profile fields and existing boot-file paths;
  registration creates `state/config.json` without changing the disks or replacing a profile.
- The **Marketplace** lists the online installers supported by `reims-util`.
  Install downloads Apple's recovery image, builds OpenCore and firmware,
  creates a qcow2 system disk, and writes an original-format `state/config.json` profile.
- A tab holds one VM. Opening a stopped VM from the home list or the `+`
  chooser starts it in its own guest window. Closing the tab leaves QEMU
  running; use **Stop** to shut the guest down.
  Status and console output refresh automatically. The console follows new
  output until you scroll up; **Jump to latest** resumes following.
- **Settings** has global options (VM root, runtime, wordmark animation) and a
  VM tab for the selected machine (CPU, memory, resolution, SSH port, guest
  shell, audio, port forwards). The VM root can be changed later; existing VMs
  keep their current location.

The window talks to an internal server bound to `127.0.0.1`; no browser tab is
opened. The server uses an OS-chosen port unless `--port` is given.

## Profile fields

New profiles use the original Weims schema: `schema: 1`,
`lane: "reims-graphics-pci"`, and the field names below. Unknown fields, including
Guest Tools settings, survive configuration edits. Existing Rust `vm.json`
profiles remain supported without automatic migration; when both formats exist,
discovery prefers `state/config.json`.

| Field | Meaning |
| --- | --- |
| `display_name` | VM name; falls back to the VM folder name. |
| `cpus`, `memory_mib` | Guest CPU count and RAM (4096-262144 MiB, multiples of 1024). |
| `resolution` | Initial guest mode, width 800-4096, height 600-2160. |
| `mac` | MAC address of the virtio NIC. `init` generates one. |
| `ssh_port` | Host port forwarded to guest port 22. |
| `ssh_user`, `ssh_key` | Login used by `test`; key auth with `BatchMode=yes`. |
| `guest_shell` | `posix` (macOS, Linux) or `cmd` (Windows guest OpenSSH). |
| `active_disk`, `opencore`, `firmware_code`, `firmware_vars`, `rom` | Existing disk and boot-file paths. |
| `recovery_image`, `recovery_attached` | Optional recovery image. |
| `borderless`, `free_pointer`, `audio` | reims window and sound switches. |
| `hostfwd` | Extra `HOST:GUEST` forwards, one per entry. |

Engine paths are separate, in a compatible `engine.json` with `Qemu`,
`RuntimeBin`, `Bios`, and `PowerShell` keys. The desktop app saves this file in
its settings directory; CLI `init` saves it beside the VM folders. Unknown
engine fields are retained. The app's selected runtime supplies paths for
original-format profiles; legacy profiles retain their explicit runtime paths.

Starts and configuration edits use the original `state/manager-launch.lock`.
New launches publish compatible PID, executable, QMP name, and loopback TCP
endpoint metadata in `state/runtime.json`. A live or uncertain runtime record
blocks a second launch even when QMP is unavailable.

## Limits

- Requires an existing runtime; it does not rebuild QEMU or reims-vgpu and does
  not download the runtime itself.
- Marketplace versions other than Tahoe use the same `reims-util` path but have
  not been booted end to end here.
- Guest Tools (clipboard, file paste, shared folders) are not reimplemented.
- Configuration compatibility does not include control of a VM already started
  by the original manager through its Unix QMP socket. Stop that VM in its owning
  manager before starting or editing it here.
- Creating profiles does not change the original manager's `library.json`.
- Project injection needs Remote Login and key auth in the guest.
  `guest_shell` is `posix` by default; set `"guest_shell": "cmd"` for a Windows
  guest. The `cmd` path is unit-tested but has not been run against a Windows
  guest.
- An install cannot be cancelled from the UI; a failed preparation leaves its
  staging folder and `PREPARATION-INCOMPLETE.txt` for inspection.

## Security notes

- QMP listens on a random `127.0.0.1` port. QEMU user networking lets the guest
  reach host loopback through `10.0.2.2`, so treat the guest as able to talk to
  QMP. Run only guests you trust.
- The app server binds to `127.0.0.1` only and accepts config paths inside
  the chosen folder.
- SSH host keys are stored per VM folder (`known_hosts`); the first connection
  is accepted automatically.

## Verification

`cargo test` covers profile validation, launch argument construction, path
quoting, MAC generation, settings, install validation and version parsing.
`cargo clippy --all-targets -- -D warnings` and `cargo build --release` are
clean. The UI was checked in WebView2 for onboarding, marketplace, settings,
tabs and error states.

The guest boot and a real marketplace install have not been run in this
development environment, so the first launch still needs a machine with the
full Weims runtime and a prepared disk. The original C# manager was used to
start and install a VM on this host; this Rust port reuses the same runtime
files and command shapes.
