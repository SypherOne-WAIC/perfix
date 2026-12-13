# Contributing to Perfix

Thank you for your interest in contributing to **Perfix**!

Perfix is an experimental operating system written primarily in Rust. Contributions of all kinds are welcome, including bug fixes, drivers, applications, documentation, testing, and improvements to existing components.

This document explains how to contribute to the project.

## Before You Start

Before working on a contribution:

1. Check the existing [GitHub Issues](https://github.com/SypherOne-WAIC/perfix/issues) to see whether the problem or feature has already been reported.
2. For major changes, open an issue first to discuss the proposed implementation.
3. Make sure you understand which architecture or component your changes affect.

Small fixes and documentation improvements generally do not require prior discussion.

## Ways to Contribute

There are several ways to help Perfix:

- **Bug fixes:** Fix crashes, incorrect behavior, and compatibility problems.
- **Hardware support:** Improve existing drivers or add support for new hardware.
- **Applications:** Develop new applications or improve existing PDesk applications.
- **PDesk SDK:** Improve the SDK and its documentation.
- **PFPak:** Improve package management and repository functionality.
- **Documentation:** Improve the Wiki, README, and development documentation.
- **Testing:** Test Perfix in QEMU and on physical hardware, and report reproducible problems.
- **Performance:** Optimize the kernel, desktop environment, and applications.

## Development Environment

Perfix requires a Rust nightly toolchain and several additional development tools.

Typical requirements include:

- Rust nightly and `rust-src`.
- Cargo.
- NASM.
- GNU linker.
- GRUB tools (`grub-mkrescue`).
- Xorriso.
- Mtools.
- DOS filesystem utilities.
- QEMU for testing.

Additional cross-compilation tools may be required for specific architectures.

For detailed build instructions and dependencies, see [BUILD.md](BUILD.md).

## Getting the Source Code

The recommended workflow is to fork the repository and clone your fork.

```bash
git clone https://github.com/YOUR_USERNAME/perfix.git
cd perfix
```

Add the original repository as an upstream remote:

```bash
git remote add upstream https://github.com/SypherOne-WAIC/perfix.git
```

Create a separate branch for your changes:

```bash
git checkout -b feature/my-change
```

Use a descriptive branch name, for example:

- `fix/ext4-read`
- `feature/usb-driver`
- `docs/pdesk-sdk`
- `improve/network-stack`

## Coding Guidelines

When contributing code, please follow these general guidelines:

- Prefer readable and maintainable code.
- Keep changes focused on a specific feature or bug.
- Avoid unrelated modifications.
- Follow the existing project structure and coding conventions.
- Use Rust where appropriate for kernel functionality.
- Keep architecture-specific code separated when necessary.
- Avoid introducing unnecessary dependencies.
- Document non-obvious behavior and important implementation details.

Perfix targets multiple architectures. When changing shared functionality, consider its behavior on i386, amd64, and aarch64.

If a feature is supported only on certain architectures, make its limitations clear.

## Testing

Testing is important because Perfix is an operating system and changes can affect low-level functionality.

Before submitting a pull request:

1. Build the affected architecture.
2. Run the relevant tests.
3. Test the changes in QEMU whenever possible.
4. Check that existing functionality has not regressed.
5. Document any untested architectures or hardware configurations.

Available build scripts include:

```bash
bash tools/build-iso.sh
bash tools/build-iso-amd64.sh
bash tools/build-iso-aarch64.sh
```

The repository also provides:

```bash
bash tools/test-all-arch.sh
```

Not every change can be tested on every architecture or physical machine. If testing is incomplete, state that clearly in your pull request.

## Submitting Changes

When your work is ready:

1. Commit your changes.
2. Push your branch to your fork.
3. Open a Pull Request against the `main` branch of the original repository.

Example:

```bash
git add .
git commit -m "Add support for ..."
git push origin feature/my-change
```

Your pull request should include:

- A clear title.
- A description of the changes.
- The reason for the changes.
- Relevant testing results.
- Known limitations or unfinished work.
- Screenshots or logs when they help explain the changes.

Keep pull requests focused. Large changes may be easier to review when split into smaller contributions.

## AI-Assisted Contributions

AI-assisted development tools may be used when contributing to Perfix.

However, contributors are responsible for the code they submit.

Please:

- Review generated code before submitting it.
- Verify that the implementation actually works.
- Test important functionality.
- Check for licensing and security problems.
- Do not submit code that you do not understand well enough to maintain or explain.

AI-generated code is not automatically correct.

## Bug Reports

If you find a bug but cannot fix it yourself, you can report it through [GitHub Issues](https://github.com/SypherOne-WAIC/perfix/issues).

A useful bug report should include:

- Perfix version.
- Architecture (i386, amd64, or aarch64).
- Hardware or QEMU configuration.
- Steps to reproduce the problem.
- Expected behavior.
- Actual behavior.
- Relevant logs, screenshots, or error messages.

Avoid including passwords, private keys, or other sensitive information in reports.

## Licensing

Perfix is distributed under the **GNU General Public License v3.0 (GPL-3.0)**.

By submitting a contribution, you agree that your contribution can be distributed under the project's GPL-3.0 license.

Do not submit code, assets, or documentation that you do not have the right to contribute.

Preserve existing copyright and license notices where applicable.

## Community and Conduct

Please be respectful when interacting with other contributors.

- Be constructive during discussions and code reviews.
- Explain technical disagreements with reasoning.
- Welcome newcomers.
- Avoid personal attacks and harassment.
- Focus discussions on improving Perfix.

## Thank You!

Every contribution helps make Perfix better.

Whether you submit a driver, fix a small bug, improve documentation, or simply test a new build, your help is appreciated.

**Thank you for contributing to Perfix!**

[GitHub Repository](https://github.com/SypherOne-WAIC/perfix) · [Perfix Wiki](https://github.com/SypherOne-WAIC/perfix/wiki) · [Report a Bug](https://github.com/SypherOne-WAIC/perfix/issues)
