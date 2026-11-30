# 03 — Hyprland session detection, and the minimize rule

Status: resolved
Category: enhancement
Blocked by: —

## Acceptance

- `shell::is_hyprland() -> bool`, answering the **session** question, not a
  per-window one. Read `HYPRLAND_INSTANCE_SIGNATURE` first; when it is absent,
  look for a signature directory under `XDG_RUNTIME_DIR` (falling back to
  `/run/user/<uid>`) named `hypr/`. True when either is found.
- The answer is resolved **once per process** behind a `OnceLock`. It cannot
  change during a session, and a bar redraws far more often than that.
- `shell::minimize_control_visible() -> bool` — `!is_hyprland()`. Named as a
  control question beside `zoom_control`, not as a platform question in the
  bar, so a future compositor joins here.
- It does **not** spawn `hyprctl`. The spec's R4 explains why the per-window
  `Unknown`/retry machinery `zoom_control` uses does not apply: whether the
  session is Hyprland does not vary per window and has no unknown state.
- Non-Linux builds answer `false` for `is_hyprland()` — compile it out, do not
  detect at runtime.
- **A test seam, so probes are not environment-dependent.** Rendering a
  control based on the process environment means a probe's expectations change
  with the machine it runs on: Station's existing probes assert
  `minimize-window` exists, and run inside the owner's Hyprland session they
  would fail for the right reason and the wrong cause. `is_hyprland()` reads
  an override first — `WARP_HYPRLAND=1` / `WARP_HYPRLAND=0` — before the
  environment checks, so a probe sets the answer it needs. Document the
  override on the function; it is a test seam, not a user setting.

## Verify

```sh
cargo test -p warpui-kit-core
cargo clippy --all-targets -p warpui-kit-core -- -D warnings
$HOME/.agents/skills/rust/scripts/check-windows.sh -p warpui-kit-core
```

Unit tests cover the pure part — the signature-to-bool decision given a
variable value and a directory-exists answer — because a test cannot set the
process's own environment safely across the parallel test harness. Assert the
process-wide resolution does not panic and stays stable across two calls.

Also assert the override wins: `WARP_HYPRLAND=1` and `=0` each produce a
different answer regardless of the real session. That assertion is what makes
the seam trustworthy for `06`'s probes.

## Files

- `kits/warpui-kit-core/src/shell.rs`
- `kits/warpui-kit-core/tests/window_controls_probe.rs`

## Notes

Measured on the owner's machine: `HYPRLAND_INSTANCE_SIGNATURE` is **unset** in
an agent shell while Hyprland runs. That is why the directory fallback exists —
an app launched from the desktop inherits the variable, but anything started
from a service, a probe, or an agent shell does not.

That same measurement is why the override is not optional: this agent shell
cannot see Hyprland at all, so without the seam a probe run here and a probe
run in the owner's terminal would disagree about the bar.
