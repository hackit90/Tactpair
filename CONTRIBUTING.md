# Contributing to Tactpair

Start with a small, reproducible change. Include the macOS version, connection type, device model, expected behavior and steps to reproduce. Use the demo for screenshots. Keep usernames, serial numbers, personal layouts, raw HID reports and configuration files out of issues and pull requests.

## Run the checks

Use the toolchain pinned in `rust-toolchain.toml`. The normal suite uses synthetic inputs and temporary directories.

```sh
cargo fmt --check
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked
python3 scripts/check_public.py
```

The Python check reads the Git index. Stage only the intended files first. Run the graphical suite on a Mac with an active graphical session. It opens the preview and tests simulated controls and error paths.

```sh
cargo run --locked --features ui-test -- --preview --snapshot-ui "$PWD/validation/ui"
```

Use an empty output directory. Inspect the screenshots and the passed list in `interaction-results.json`. The final failure state exercises service interruption. It is intentional. Keep generated evidence out of Git.

Two additional checks contact public services or require an installed Karabiner CLI.

```sh
cargo test --locked --lib firmware::tests::check_live_keyboard_release -- --ignored --exact
cargo test --locked --test installed_dependencies -- --ignored
```

## Review expectations

- Keep USB access, downloads and filesystem work off the UI thread.
- Cover disconnection, stale device state and readback errors. Test new reports with fixtures before connecting hardware. Never guess at write commands.
- Keep simulated edits in memory in both previews. Confirm that a failed operation preserves unsaved edits.
- Test a narrow window, keyboard navigation and contrast. Submit demo screenshots with visible changes.
- Run hardware write tests only with permission, a known starting value and a way to verify the result.
