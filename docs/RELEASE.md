# Source release checklist

1. Match the Cargo version, lockfile, bundle version and release notes. Use a clean checkout on the target architecture.
2. Run the checks in [Contributing](../CONTRIBUTING.md) and review the macOS workflow. Keep the first hosted workflow result distinct from local checks.
3. Build all three bundles using the [README](../README.md). Verify each signature and version. Test first install and replacement in an isolated account.
4. Inspect the sample screenshots at 920 × 680 and 1280 × 900. Exercise the device preview with USB and verify that existing preferences and Karabiner rules are unchanged.
5. Record hardware tests separately by model and transport. Never infer physical writes, wireless support or a firmware update from a demo.
6. Check tracked files, all reachable history and the extracted source archive for secrets, author metadata, personal paths, generated logs and binary artifacts. Review third-party notices. Only publish reviewed sample screenshots.
7. Publish source from the reviewed commit. Enable private vulnerability reporting and verify the public source archive. Keep local bundles private. A binary release needs a separate signing, notarization, license review and clean-machine verification process.
