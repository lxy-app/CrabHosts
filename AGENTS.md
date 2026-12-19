# CrabHosts agent guide

## Project map

- `crates/core`: UI-independent model, validation, profile storage, device-local multi-profile activation, managed hosts blocks, backups, atomic writes, and privileged-plan verification.
- `crates/system-client`: shared Rust client for desktop and CLI, plus the macOS XPC/SMAppService native bridge.
- `crates/cli`: the `crab` binary and stable JSON automation contract.
- `crates/desktop-app`: UI-independent desktop controller, preference/CLI-install/login-item/Helper modules, and the safety transactions shared by future desktop shells. Do not duplicate plan confirmation, activation, or preference transactions in a UI shell.
- `apps/desktop`: legacy Slint desktop shell with the fuller Tray/settings/Helper-install flows; retained as rollback. It depends on the shared client library rather than spawning the CLI.
- `apps/desktop-gpui`: GPUI desktop shell, new neutral light/dark theme, and the desktop binary built by the 0.2.0 packaging scripts. Its Profile/记录/激活/删除/编辑/导入/预览/应用/偏好、Helper status/install/update、全屏差异查看 and dynamic Tray menu are wired to `crates/desktop-app`. GPUI UI test parity, native macOS acceptance, and removing the legacy Slint shell remain. See `docs/gpui-migration-plan.md` before moving functionality into it.
- `apps/macos-helper`: signed root launchd executable; production writes use fixed `/etc/hosts` and never read CrabHosts path overrides.
- `docs/macos-helper.md`: Helper signing, installation, threat model, and verification boundaries.
- `docs/desktop-tray-settings.md`: Tray, settings, preference transactions, and native verification boundaries.
- `skills/crabhosts`: canonical Agent Skill. Update it whenever the CLI contract or safety workflow changes.
- `docs/sync.md`: synchronization design. Do not describe planned network features as implemented.

## Toolchain and commands

The workspace uses Rust 2024 edition. Core, CLI, Helper, and the legacy Slint desktop declare Rust 1.88 as MSRV in `Cargo.toml`; `apps/desktop-gpui` and `scripts/package-macos.sh` require Rust 1.100.1 (validated) and the Xcode Metal Toolchain.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo test -p crabhosts-desktop --features ui-tests
cargo test -p crabhosts-desktop-app
cargo run -p crabhosts-cli -- --help
cargo run -p crabhosts-desktop
cargo run -p crabhosts-desktop-gpui
```

Slint UI lives in `apps/desktop/ui/main.slint` and is compiled by `apps/desktop/build.rs`. The GPUI shell lives in `apps/desktop-gpui`, is the desktop binary in the macOS package, and is currently macOS-only verified; the development bundle runner is `scripts/run-macos.sh`.

## Safety boundaries

- Never use the real `/etc/hosts` or Windows hosts file in tests.
- Tests and manual demos must set both `CRABHOSTS_HOME` and `CRABHOSTS_HOSTS_FILE` to temporary paths.
- Profile edits and activate/deactivate changes must not implicitly modify system hosts.
- System writes require a plan and explicit confirmation. Applying the full active Profile set preserves unmanaged lines and other active Profiles; restore intentionally restores a complete backup snapshot. Always create a backup and reject stale plans.
- AI-driven writes must bind approval to the dry-run `plan_id` by passing `--expected-plan <plan-id>` together with `--yes`.
- Never add implicit `sudo`, AppleScript elevation, shell interpolation, or remote-triggered automatic apply.
- Do not commit credentials, sync keys, real user hosts backups, or local absolute paths.
- JSON success envelope: `{ok, command, data}`; error envelope: `{ok, error: {code, message}}`.
- Confirmation required exits 3, permission denied exits 4, stale plan/conflict exits 5.

## Change conventions

- Keep synchronization metadata and stable entry/profile IDs in the core model; device-local apply state must not leak into synced documents. Use `Storage::update_activation` for every activation read-modify-write so desktop and CLI cannot lose concurrent updates.
- Validate IP addresses, hostnames, names, comments, schema versions, and managed block markers in the core layer.
- Prefer additive CLI changes. If output fields change, update `skills/crabhosts/references/cli.md` and integration tests in the same change.
- Do not mark sync, privilege helpers, or platform support complete without an implementation and real verification.
