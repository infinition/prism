<p align="center">
  <img src=".github/prism.png" alt="Prism icon" width="128">
</p>

# Prism

[![License](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE) ![Rust](https://img.shields.io/badge/Rust-000000?style=flat&logo=rust&logoColor=white) [![Release](https://img.shields.io/github/v/release/infinition/prism?style=flat)](https://github.com/infinition/prism/releases) [![Buy Me a Coffee](https://img.shields.io/badge/Buy%20Me%20a%20Coffee-ffdd00?style=flat&logo=buy-me-a-coffee&logoColor=black)](https://buymeacoffee.com/infinition)

Codebase analyzer and AI context bundler written in Rust.

<img width="824" height="455" alt="Prism interface screenshot" src="https://github.com/user-attachments/assets/07bb31fd-cb80-49c2-a8fe-690cd28c3e8e" />

## Features

- **Context Bundler**: Packages codebase directories into a consolidated text file for LLM prompts, including ASCII file trees.
- **Visualizer**: Generates interactive treemaps and bar charts inspired by SpaceSniffer to inspect codebase composition.
- **Real-time Watcher**: Monitors file system events to update statistics dynamically.
- **Performance**: Written in Rust using zero-copy analysis for high throughput.

## Build & Run

Build the release binary:
```bash
cargo build --release
```

Run the application:
```bash
./target/release/prism.exe
```

## CI/CD

Pushing a `v*` release tag triggers an automated build and release pipeline for Windows targets.

## Star History

<a href="https://www.star-history.com/?repos=infinition%2Fprism&type=date&legend=top-left">
 <picture>
   <source media="(prefers-color-scheme: dark)" srcset="https://api.star-history.com/chart?repos=infinition/prism&type=date&theme=dark&legend=top-left" />
   <source media="(prefers-color-scheme: light)" srcset="https://api.star-history.com/chart?repos=infinition/prism&type=date&legend=top-left" />
   <img alt="Star History Chart" src="https://api.star-history.com/chart?repos=infinition/prism&type=date&legend=top-left" />
 </picture>
</a>

## License

MIT. See [LICENSE](LICENSE).
