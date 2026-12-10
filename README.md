# RustyTM

[![License: MIT](https://img.shields.io/github/license/hansipie/RustyTM?color=blue)](LICENSE)
[![Language: Rust](https://img.shields.io/badge/language-Rust-dea584?logo=rust&logoColor=white)](https://www.rust-lang.org)
[![Rust edition 2021](https://img.shields.io/badge/edition-2021-orange?logo=rust&logoColor=white)](Cargo.toml)
[![Version](https://img.shields.io/github/v/release/hansipie/RustyTM?display_name=tag&sort=semver)](https://github.com/hansipie/RustyTM/releases)
[![Platform: Linux](https://img.shields.io/badge/platform-Linux-informational?logo=linux&logoColor=white)](#)
[![TUI: ratatui](https://img.shields.io/badge/TUI-ratatui-5c6bc0)](https://ratatui.rs)
[![Last commit](https://img.shields.io/github/last-commit/hansipie/RustyTM)](https://github.com/hansipie/RustyTM/commits/main)
[![Code size](https://img.shields.io/github/languages/code-size/hansipie/RustyTM)](https://github.com/hansipie/RustyTM)
[![Stars](https://img.shields.io/github/stars/hansipie/RustyTM?style=flat)](https://github.com/hansipie/RustyTM/stargazers)

<p align="center">
  <img src="https://raw.githubusercontent.com/hansipie/RustyTM/main/docs/slideshow.svg" alt="RustyTM slideshow: Summary, Processes, Performance, GPU, System Info, Power &amp; Freq, Thermals, Battery, Drivers, Disk Space, Benchmarks" width="900">
  <br>
  <sub>Slideshow of the main pages (rendered with <code>rustytm --dump=&lt;page&gt;</code>)</sub>
</p>

Task manager for Linux, written in Rust (terminal UI, ratatui). Original implementation: every
collector reads `/proc` (including `/proc/<pid>/fdinfo` for per-process GPU usage), `/sys`, `systemctl`, `loginctl`, `nvidia-smi` directly. No licence key, no
feature gating: all pages are enabled.

## Install

    cargo install rustytm --locked        # from crates.io
    rustytm update                        # later: check crates.io and install the latest version

Or from source:

    cargo build --release
    ./target/release/rustytm                 # interactive
    ./target/release/rustytm --page=drivers
    ./target/release/rustytm --dump=connections --size=160x40   # render a page as text
    ./target/release/rustytm --self-test
    ./target/release/rustytm --record=30     # headless Flight Recorder -> *.rustytmtrace
    ./target/release/rustytm --bench=cpu|disk|gpu|internet|all
    ./target/release/rustytm --mcp-http     # MCP server for AI assistants, no UI (see below)

Pages: Summary, Processes (tree, signals, nice, affinity, details, GPU and VRAM columns), Performance (CPU/memory/disks/
network/GPU, see below), App history, Startup apps, Users, Services, System Info (export; memory and Wi-Fi details), Power & Freq,
Thermals (one graph per temperature sensor: dashboard or single-sensor view, `↑↓` to cycle, `v` to switch, `f` for
full screen), Battery (laptop and peripheral batteries: status, energy, power, health, cycles, charge and power graphs with a
forecast to empty or full), Flight Recorder (record, save, validate, replay), Connections, Open files (every process's open file descriptors,
filtered by type: files, directories, devices, pipes, sockets, anon inodes; `F` on Processes opens one process's), Installed Apps (uninstall with `u`), Drivers (kernel
modules), Disk Space (scanner), Benchmarks (CPU, disk, GPU, internet), Disk Health (SMART), Settings. Press `?` for keys.

GPU page (Performance has one entry per GPU, and `c` switches to a single "All GPUs" entry):
dedicated memory (VRAM) and shared memory (GTT) bars, with the VRAM bar split in coloured portions by runtime;
utilization and memory history; clocks, power, temperature, video encode/decode, and for NVIDIA the
performance state, PCIe link and throttle reasons. Per process: dedicated and shared memory and the
load of each engine, grouped as 3D, Compute, Copy and Video, plus the runtime detected from the
libraries the process loaded (CUDA, HIP, ggml, ONNX, OpenCL, Level Zero, Vulkan, OpenGL, Video; a
hint of what it uses, not proof). "By runtime" and "By engine" summarise the occupancy. AMD and Intel
processes come from the DRM statistics in `/proc/<pid>/fdinfo`, NVIDIA processes from `nvidia-smi`;
processes of other users cannot be inspected and are only counted. The combined view adds the cards up
(memory, power) and draws one utilization line per GPU. Per-process GPU data is collected only while the
Processes or Performance page is open; a process that starts using the GPU can take a few seconds to appear.

Resource use: RustyTM redraws only when something changed and keeps per-process details between
samples, so it stays light while it runs (a few percent of one core and about 10 MB of memory).

Update notice: when you quit, RustyTM prints a message on the standard output if crates.io has a newer
version (the check runs in the background, times out after 2 seconds and says nothing if it fails).
Set `RUSTYTM_NO_UPDATE_CHECK=1` to turn it off.

Graphs share one look on every page (drawn with [tui-chart](https://crates.io/crates/tui-chart)):
smoothed braille area charts, a green → amber → red fill by level for load and temperatures, one
color per direction for disk and network throughput (auto-scaled to round values, in bytes or bits
per second as set), min / max / average over the window in the bottom border, and axes when the
chart is large enough. Graph colors need a terminal with 24-bit color.

The GPU benchmark (FP32 compute and memory copy bandwidth) uses OpenCL, loaded at run time with
`dlopen`: nothing to link at build time, and without an OpenCL driver (vendor driver or Mesa
rusticl) the test just reports that no GPU was found.

Optional tools: `smartctl` (smartmontools) for Disk Health, `iw` and `nmcli` for Wi-Fi details,
`dmidecode` for memory modules. SMART and `dmidecode` usually need root (run with `sudo`, or allow
passwordless `sudo smartctl`/`dmidecode`). Uninstalling supports flatpak, snap, dnf, rpm-ostree,
apt and rpm, asks for confirmation and escalates with `pkexec` when needed.

## MCP server (AI assistants)

RustyTM can give an AI assistant (any [MCP](https://modelcontextprotocol.io) client: Claude Code,
Claude Desktop...) access to its data and actions. Turn on **MCP server for AI assistants** on the
Settings page: the running RustyTM then listens on `http://127.0.0.1:7419/mcp` (Streamable HTTP,
JSON responses; loopback only, the port is a setting). Every request needs the access token generated
when the server is first turned on. The Settings page shows the address and the command to add it to
Claude Code (Enter on "copy the Claude Code setup command" copies it):

    claude mcp add --transport http rustytm http://127.0.0.1:7419/mcp --header "Authorization: Bearer <token>"

Without the UI: `rustytm --mcp-http[=PORT]` serves the same endpoint headless (it prints the command
above), and `rustytm --mcp` speaks MCP on stdin/stdout for clients that launch the program themselves
(`claude mcp add rustytm -- rustytm --mcp`). Both start the server whatever the Settings page says:
launching them is the opt-in. They use the same "allow actions" setting.

Security: the server listens on `127.0.0.1` only and refuses requests without the token, or coming
from a web page of another site (Origin check). Requests are limited to 1 MB and 10 seconds, and
clients that have not sent the token yet get only a few connection slots, so they cannot lock out
yours. The token is kept in `settings.json`, which RustyTM writes readable by you only (mode 600),
and `get_settings` never returns it.

Read tools (always available): `get_overview`, `get_cpu`, `get_memory`, `get_disks`, `get_network`,
`get_gpus` (with per-process GPU use), `get_history`, `list_processes` (filter, sort, limit),
`get_process` (full details), `get_sensors`, `get_batteries`, `get_connections`, `get_open_files`, `get_kernel_modules`,
`get_installed_apps`, `get_disk_health`, `get_startup_apps`, `get_services`, `get_users`,
`get_system_info`, `get_app_history`, `get_disk_scan`, `get_benchmarks`, `get_recorder`, `get_trace`,
`get_settings`. Data collected in the background (services, connections...) is gathered on demand.
`get_trace` only reads `.rustytmtrace` files from the Flight Recorder folder.

Action tools, only listed when **MCP server: allow actions** is on (off by default):
`signal_process` (terminate, kill, stop, continue, any signal, optionally the whole tree),
`set_process_priority`, `set_process_affinity`, `write_process_report`, `run_program`,
`service_action` (start, stop, restart, enable, disable), `set_startup_app_enabled`, `lock_session`,
`terminate_session`, `uninstall_app`, `start_disk_scan`, `pause_disk_scan`, `stop_disk_scan`,
`start_benchmark`, `cancel_benchmark`, `clear_benchmark_history`, `start_recording`,
`stop_recording`, `save_recording`, `discard_recording`, `export_system_info`, `clear_app_history`,
`change_setting` (not the MCP settings), `show_page`. They act at once, without the confirmation the
UI asks for, and run with your rights; each one is announced in the status bar. `run_program` lets
the assistant run any command as you: allow actions only for a client whose permission prompts you
trust. "New access token" on the Settings page revokes the clients set up so far.

Service and session actions (from the UI or MCP) run in the background, so the screen never freezes
while systemctl, loginctl or the pkexec password dialog runs. One action at a time per service or
session; the status bar shows each result, failures first. They are stopped after 120 seconds
without an answer.

Not implemented: video (WebM) recording, tray gadgets / pop-out / screensaver /
global shortcut (these need a GUI toolkit), localisation.
Settings: `~/.config/rustytm/settings.json`; data: `~/.local/share/rustytm/`.
