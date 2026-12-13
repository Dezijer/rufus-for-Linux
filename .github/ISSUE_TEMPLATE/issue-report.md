---
name: Linux CLI bug report
about: Report an issue building or running rufus-linux
title: '[Linux] '
---

<!-- Remove private paths and identifiers. Do not repeat a disk write to collect a log. -->

## What happened?

Describe the observed behaviour and the expected result.

## Environment

- Distribution and version
- Kernel and architecture (`uname -srmo`)
- CLI version (`rufus-linux --version`) and commit, if known
- Rust version for build problems (`rustc --version`)
- Image type and size, if applicable
- USB capacity and logical sector size, if applicable

## Steps and output

Include the command you ran, any error text, and the last successful step.
For installer builds, include the versions of 7-Zip, mtools and wimlib if available.

AI usage statement
------------------
- [ ] I declare to take responsibility for this report
- Check **one** of the following:
  - [ ] I certify that no AI/LLM tooling was used in the generation of this report
  - [ ] AI/LLM tooling was used, and:
    - [ ] I certify to have read [Rufus AI policy](https://github.com/pbatard/rufus/wiki/AI-Policy.md)
    - [ ] I certify all AI/LLM models used for research and coding are mentioned in an Assisted-by trailer
