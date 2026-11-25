# Agent backup preview growth estimate

The preview reports estimated file growth after the first backup. Discovery counts ordinary bytes and native-zstd bytes. The archive is initialized with an empty search index before each measurement. The test runs one backup, closes it, and subtracts the initial footprint of each role. Charged bytes include reusable pages.

`measured-first-backup-v2` uses the committed size-budget generator. Claude Code and Pi supply ordinary files. Codex and DeepSeek each supply both native transports, with complete turns and associated attachments retained. The fixture rewinds the growing files to the first capture boundary and alternates compressed transcripts between ordinary JSON Lines and native zstd. A session with an external file attachment goes into the ordinary cohort with that file. The four coefficient arrays give thousandths of an on-disk native byte, in evidence, read model and search order.

The provisional macOS arm64 release measurements use two training seeds, each run twice (`0x5eed0a4c41ce2026` and that seed XOR `0x87af`). Each coefficient is `ceil(1000 × summed role growth / summed source bytes)` within its mode and transport. The held-out seed (the base seed XOR `0x162c`) contributes no training bytes. Each preview role rounds up after combining its two weighted inputs. Archive size varies with native compression, record density and indexed vocabulary.

| Mode      | Transport   | Coefficients (E, R, search) | Held-out predicted bytes       | Held-out measured bytes        | Total error |
| --------- | ----------- | --------------------------- | ------------------------------ | ------------------------------ | ----------: |
| Plaintext | Ordinary    | 322, 219, 13                | 12,137,484, 8,254,997, 490,023 | 11,870,208, 7,995,392, 454,159 |      +2.77% |
| Encrypted | Ordinary    | 324, 220, 13                | 12,212,872, 8,292,691, 490,023 | 11,956,224, 8,105,984, 454,637 |      +2.33% |
| Plaintext | Native zstd | 1,004, 288, 23              | 7,081,547, 2,031,360, 162,227  | 7,073,792, 2,035,712, 148,071  |      +0.19% |
| Encrypted | Native zstd | 1,011, 291, 23              | 7,130,920, 2,052,520, 162,227  | 7,122,944, 2,064,384, 148,485  |      +0.11% |

From the repository root, repeat the measurement on Linux with the following command. [Per-run measurements](validation/preview-growth-first-backup.jsonl)

```sh
CARGO_INCREMENTAL=0 cargo test --manifest-path src-tauri/Cargo.toml --release -p agent-history --test size_budget measure_preview_growth -- --ignored --nocapture --test-threads=1
```
