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
- An existing Weims runtime (QEMU with `reims-graphics-pci`, firmware, drivers,
  OpenCore image, driver ROM). The Runtime section of the original project
  builds it.
- A macOS guest with **Remote Login** enabled and an SSH key installed for the
  profile user. Project injection and test commands use the host `ssh` and
  `scp` clients.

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

macos-vm doctor --config D:\VMs\Tahoe\vm.json
macos-vm start  --config D:\VMs\Tahoe\vm.json
macos-vm status --config D:\VMs\Tahoe\vm.json
macos-vm stop   --config D:\VMs\Tahoe\vm.json          # asked macOS to shut down
macos-vm stop   --config D:\VMs\Tahoe\vm.json --force  # quit QEMU now

# Inject .\my-project and run its tests in the guest.
macos-vm test --config D:\VMs\Tahoe\vm.json `
  --project .\my-project --command "npm test"
```

Forward more ports by adding them to `hostfwd` in `vm.json`:

```json
"hostfwd": ["3000:3000", "5432:5432"]
```

Then `http://127.0.0.1:3000` on the host reaches port 3000 in the guest while
the VM runs.

## App

```powershell
cargo run
# or, with a folder of VM profiles
cargo run -- ui --dir D:\VMs
```

`macos-vm` without a subcommand opens the desktop app. It is a native window
(WebView2) with the same UI: it lists every `<vm>\vm.json` under the folder,
can start and stop a VM, show the QEMU log, and run a project test. The layout
follows the OpenCode Desktop style used by Autark: dark, compact, mono labels.
The window talks to an internal server bound to `127.0.0.1` on an OS-chosen
port; no browser tab is opened.

## Profile fields

| Field | Meaning |
| --- | --- |
| `cpus`, `memory_mib` | Guest CPU count and RAM (4096-262144 MiB, multiples of 1024). |
| `resolution` | Initial guest mode, width 800-4096, height 600-2160. |
| `mac` | MAC address of the virtio NIC. `init` generates one. |
| `ssh_port` | Host port forwarded to guest port 22. |
| `ssh_user`, `ssh_key` | Login used by `test`; key auth with `BatchMode=yes`. |
| `guest_shell` | `posix` (macOS, Linux) or `cmd` (Windows guest OpenSSH). |
| `qemu`, `bios`, `runtime_bin` | Runtime binaries and firmware folder. |
| `disk`, `opencore`, `firmware_code`, `firmware_vars`, `rom` | Boot files. |
| `recovery`, `recovery_attached` | Optional recovery image. |
| `borderless`, `free_pointer`, `audio` | reims window and sound switches. |
| `hostfwd` | Extra `HOST:GUEST` forwards, one per entry. |

## Limits

- Requires an existing runtime; it does not rebuild QEMU or reims-vgpu.
- Guest Tools (clipboard, file paste, shared folders) are not reimplemented.
- Project injection needs Remote Login and key auth in the guest.
  `guest_shell` is `posix` by default; set `"guest_shell": "cmd"` for a Windows
  guest. The `cmd` path is unit-tested but has not been run against a Windows
  guest.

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
quoting and MAC generation. The launch path has not been run against a real
macOS image in this development environment, so the first boot still needs a
machine with the full Weims runtime and a prepared disk.
