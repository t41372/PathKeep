# Agent history backup speed

First-backup medians fell from 254.94 s to 179.26 s. Release measurements used encrypted archives on Linux (four EPYC vCPUs with SHA-NI, 16 GB RAM). Each repetition captures 929 synthetic Claude transcripts and 305 compressed Codex rollouts (2,011,367,862 bytes), repeats unchanged, then appends 20 and adds 20. Timing includes indexing and cleanup.

## Original baseline

| Scenario  |                   Wall s |             Source MB/s |               Files/s |             Peak RSS MiB |
| --------- | -----------------------: | ----------------------: | --------------------: | -----------------------: |
| first     | 262.87 / 241.50 / 254.94 |      7.65 / 8.33 / 7.89 |    4.69 / 5.11 / 4.84 | 208.96 / 205.90 / 207.50 |
| unchanged |    19.96 / 19.89 / 37.30 | 100.77 / 101.15 / 53.92 | 61.82 / 62.05 / 33.08 | 208.98 / 205.89 / 207.50 |
| changed   |    25.98 / 34.23 / 23.86 |   77.62 / 58.92 / 84.52 | 48.27 / 36.64 / 52.56 | 216.30 / 214.57 / 212.24 |

A small Claude file made 43 writer requests on first capture and eight unchanged. In a four-second first-capture sample, the coordinator spent 2.738 s waiting on writers and 0.603 s waiting on readers. Writer waits (s).

| Call site             |    s | Call site                 |    s | Call site             |    s |
| --------------------- | ---: | ------------------------- | ---: | --------------------- | ---: |
| Page buffer flush     | .543 | Chat/insight insert flush | .373 | Publish reader heads  | .173 |
| Build reader pages    | .158 | Register source           | .146 | Publish staged source | .145 |
| Prepare head decision | .142 | Prepare membership        | .120 | Stage capture reader  | .115 |
| Commit revision       | .101 | Lookup run next           | .088 | Append chunk          | .085 |
| Set coverage          | .076 | Observe membership        | .074 | Save lookup run       | .068 |
| Prepare projection    | .066 | Observe source            | .058 | Save parse report     | .057 |
| Begin revision        | .057 | Capture raw               | .050 | Finish fact pages     | .045 |

Originally capture hashed both source passes, slices and revision, then verified the sealed manifest. Readiness, parsing, reader construction and native identity each opened retained input again. Even a header read authenticated its entire slice.

## Implementation measurements

Wall seconds and peak RSS (MiB) are in repetition order. Median traffic is source reads / native-content SHA / evidence inflation / native zstd decoding, divided by on-disk source bytes. The final column gives evidence and read-model reads/writes per decimal MB. Some early runs shared the machine with compilation. A late isolated original control took 223.57/18.28/23.14 s.

| Experiment   | Scenario  |               Wall s |          Peak MiB | Byte multiples           | Requests/MB (evidence; model) |
| ------------ | --------- | -------------------: | ----------------: | ------------------------ | ----------------------------- |
| 1 Counters   | first     | 273.49/262.59/234.84 | 197.5/201.3/205.3 | 2.014/11.065/3.249/0.996 | 23.76/7.69; 27.60/29.33       |
| 1 Counters   | unchanged |    43.38/56.89/18.83 | 182.3/184.1/180.6 | 1.000/1.532/0.389/0.009  | 5.53/3.72; 2.47/1.23          |
| 1 Counters   | changed   |    26.76/26.45/31.74 | 184.9/199.9/192.8 | 1.008/1.631/0.412/0.028  | 6.25/3.91; 3.41/1.96          |
| 2 Comparison | first     | 303.21/329.34/252.82 | 209.9/209.3/212.0 | 2.014/11.065/3.249/0.996 | 23.76/7.69; 27.60/29.33       |
| 2 Comparison | unchanged |    81.95/57.52/17.82 | 209.9/209.3/212.0 | 1.000/1.532/0.389/0.009  | 5.53/3.72; 2.47/1.23          |
| 2 Comparison | changed   |    38.90/35.71/35.08 | 223.4/217.0/219.7 | 1.008/1.631/0.412/0.028  | 6.25/3.91; 3.41/1.96          |
| 3 Per file   | first     | 227.18/217.87/198.89 | 221.0/221.8/222.7 | 2.014/11.065/3.249/0.996 | 22.53/3.16; 27.60/24.18       |
| 3 Per file   | unchanged |    13.31/15.95/13.16 | 221.0/221.8/222.7 | 1.000/1.532/0.389/0.009  | 4.92/1.88; 2.47/1.23          |
| 3 Per file   | changed   |    18.50/22.61/20.30 | 202.9/228.7/229.5 | 1.008/1.631/0.412/0.028  | 5.61/1.96; 3.41/1.86          |
| 3 Grouped    | first     | 227.83/199.22/195.88 | 222.7/222.7/234.0 | 2.014/11.065/3.249/0.996 | 22.53/3.16; 26.13/23.44       |
| 3 Grouped    | unchanged |    16.43/12.31/13.25 | 222.7/222.7/234.0 | 1.000/1.532/0.389/0.009  | 4.92/1.88; 2.09/1.23          |
| 3 Grouped    | changed   |    18.96/17.13/17.44 | 229.0/229.2/234.8 | 1.008/1.631/0.412/0.028  | 5.61/1.96; 3.01/1.86          |
| 4 Buffer     | first     | 195.19/185.91/185.27 | 243.7/241.9/239.1 | 2.014/6.702/1.621/0.996  | 16.39/3.16; 27.60/24.18       |
| 4 Buffer     | unchanged |    15.88/12.98/12.75 | 243.7/241.9/239.1 | 1.000/1.532/0.389/0.009  | 4.92/1.88; 2.47/1.23          |
| 4 Buffer     | changed   |    19.86/17.48/17.60 | 253.9/242.0/249.4 | 1.008/1.575/0.395/0.028  | 5.41/1.96; 3.41/1.86          |
| 5 Lanes      | first     | 176.49/179.26/181.15 | 272.6/269.1/248.1 | 2.014/6.702/1.621/1.060  | 16.39/3.16; 27.60/24.18       |
| 5 Lanes      | unchanged |    13.11/13.06/12.99 | 272.6/269.1/225.4 | 1.000/1.532/0.389/0.009  | 4.92/1.88; 2.47/1.23          |
| 5 Lanes      | changed   |    17.59/17.58/17.21 | 278.9/282.0/241.4 | 1.008/1.575/0.395/0.028  | 5.41/1.96; 3.41/1.86          |

Admission combines registration, sighting and visit. Small captures allocate, attach and seal together, then verify the stored manifest through EOF. The coverage fence precedes the evidence head commit. Source projection switching precedes membership. Private page writes group up to 512 KiB encoded or 32 pieces, with flushes before dependent reads and final signing. Existing schemas, codecs and retention rules apply.

The coordinator reuses up to 16 MiB of freshly verified native bytes for readiness, both decoders and identity. Large and unchanged revisions keep retained reads. Selecting an older duplicate discards the new buffer. Only SQLite logical output needs a separate whole-stream accumulator. First-backup native-content SHA fell from 11.065× to 6.702×. Counts exclude index hashes and encryption.

On four or more available CPUs, two bounded lanes overlap fresh Claude/Codex inspection, compression and parsing. Each reserves 8 MiB of input. Partial scans, references and gap writes use the ordered parser. Extra speculative zstd decoding raised transport output from 0.996× to 1.060×. The coordinator rechecks the grant and digest, discards stale work and owns all writes, diagnostics and progress. With a 526,000,068-byte transcript, the three scenarios took 205.50/13.24/19.01 s and peaked at 289.0/289.0/295.4 MiB. The largest file occupied 24.65 s of the first backup.

Cross-file head batching saved about 3% of model writes. Paired first-backup differences were +0.65, −18.64 and −3.02 s, a median improvement of 1.5%. Per-file publication shipped.

## Largest-file append

Three successive turns were appended to the default corpus's 300,010,850-byte Claude transcript. Each run captured one file and verified 1,233 unchanged files. Raw time is the coordinator interval from finding that file to its raw commit.

| Version                      | Raw s             | Whole backup s       |
| ---------------------------- | ----------------- | -------------------- |
| Original deduplication       | 1.658/1.855/1.761 | 40.800/42.304/39.096 |
| Eager encoding               | 8.427/2.538/2.539 | 94.221/35.601/31.449 |
| Shared attachment with reuse | 1.432/1.391/1.342 | 25.560/25.479/25.233 |

The first eager sample overlapped compilation. Both later raw times exceeded the original median. An intermediate reuse build measured 1.402 s median raw. The shared path hashes each slice, probes existing zstd content and encodes misses outside the writer. Reclamation between lookup and attachment causes a bounded retry. This adds a reader lookup to fresh zstd slices in exchange for avoiding repeated compression on appends.

## Validation and use

The comparison contained 1,254 sources, 1,274 revision manifests, 1,254 complete conversation exports and 20 fixed search result pages. The compressed dump was 776,485,354 bytes with SHA-256 `5ec8d780aa07d87eb3f3a2b3a9465893e17fd3797d1f61cc669825fad637d09f`. Archived native timestamps and public result ordering were preserved. Fixed roots preserved source IDs.

`backup_speed` reports wall time, source MB/s, files/s and peak RSS. Use `BACKUP_SPEED_MB` to scale, `BACKUP_SPEED_LARGE` for 526 MB, `BACKUP_SPEED_APPEND_LARGEST` for append measurements, and `BACKUP_SPEED_BASE` for the folder that holds the corpus (default: the system's temporary folder). Peak RSS is reported on Linux only. The app logs counts and phase times for each backup. Cancellation reached both blocked lanes within the one-second test deadline. The final cleanup repetition took 218.660/12.633/17.945 s and reproduced the reference hash before the comparison example was retired.

A direct observation on the successor takes precedence. Reusing an existing raw revision leaves its binding history intact.
