# Security Policy

## Supported Versions

Security fixes are applied to the latest Cove release on `main`.

| Version | Supported |
| ------- | --------- |
| 0.9.x   | Yes       |
| < 0.9   | No        |

## Reporting a Vulnerability

Please report suspected security vulnerabilities privately using **GitHub Private Vulnerability Reporting**:

1. Open the **Security** tab of `AOE-234/cove`.
2. Choose **Advisories** → **Report a vulnerability**.
3. Include the Cove version, macOS version, steps to reproduce, and any minimal sample file needed to confirm the issue.

Please do not open public GitHub issues for unpatched vulnerabilities. Reports are reviewed as quickly as possible, and fixes are coordinated before public disclosure.

## Security & Trust Notes

- **Local-first design:** Cove reads and writes documents locally on your Mac. It does not include telemetry, analytics, or automatic background phone-home checks.
- **File safety:** PDFs are validated before replacing originals, atomic writes are used, and external file replacements are detected so newer files are not silently overwritten.
- **Code signing:** Prebuilt `.dmg` releases are signed with Cove’s own certificate and do not have Apple notarization. Public builds verify a separate Ed25519 signature on the update manifest before downloading a package. You can verify the SHA-256 checksum published on each GitHub Release or build directly from source (`packaging/macos/bundle.sh`).
- **Third-party libraries:** Cove builds on [prev](https://github.com/scrambletoolsllc/prev), [MuPDF](https://mupdf.com), and a decode-only bundled `libheif` (licenses listed in `docs/THIRD-PARTY.md`).
