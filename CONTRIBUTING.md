# Contributing to Nefertiti

Thank you for your interest in contributing to the **Nefertiti Hive Ecosystem**, maintained by **GWG Laboratories LLC**.

## License

Nefertiti is licensed under the **GNU Affero General Public License v3.0 (AGPL-3.0)**. See [LICENSE](LICENSE) for full terms.

All contributions submitted to this repository are licensed under AGPL-3.0, and third-party components remain under their respective licenses as documented in [THIRD-PARTY-NOTICES.md](THIRD-PARTY-NOTICES.md).

---

## Developer Certificate of Origin (DCO)

Every commit submitted to this repository must include a `Signed-off-by` line certifying that you have the right to submit the work under the **Developer Certificate of Origin (DCO) v1.1** (<https://developercertificate.org/>).

By adding a `Signed-off-by` line to your commit message, you confirm that:
1. You created the contribution yourself (or have the right to submit it under the project's open-source license).
2. Any work derived from existing open-source material complies with its license terms.
3. You understand the contribution and your sign-off are public and permanently recorded in git history.

Use the `-s` flag with `git commit` to add your sign-off automatically:

```bash
git commit -s -m "feat: concise description of your change"
```

Example commit trailer:
```text
Signed-off-by: Your Name <your.email@example.com>
```

Pull requests containing commits without a valid `Signed-off-by` trailer cannot be merged.

---

## Pull Request Workflow

1. **Fork & Branch**: Fork the repository and create a feature or bugfix branch from `main`.
2. **Keep Changes Focused**: Scope each pull request to a single feature, fix, or improvement.
3. **Never Commit Secrets**: Do not commit `.env` files, API keys, certificates, credentials, database dumps, or local machine paths.
4. **Verify Locally**: Ensure affected Rust (`cargo check`), Go (`go build ./...`), Python, or Frontend (`npm run build`) targets compile cleanly before opening a PR.
5. **Sign Off & Open PR**: Sign off all commits (`git commit -s`) and describe the motivation, scope, and verification steps in your pull request description.

---

## Reporting Security Issues

Please **do not** open public GitHub issues for suspected security vulnerabilities. Report them privately to:
- **Security / Legal Contact:** `legal@gwglaboratories.com`
- **General Inquiries:** `contact@gwglaboratories.com`
