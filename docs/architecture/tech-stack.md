# 技術棧與平台

> 從 [vision-and-requirements.md](../vision-and-requirements.md) 抽出，方便架構決策查閱。

---

## 技術棧

| 層面             | 選型                                                                                                | 理由                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| ---------------- | --------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 桌面框架         | Tauri 2                                                                                             | 跨平台、Rust 核心、輕量級                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| 核心邏輯         | Rust workspace（vault-core, vault-worker, vault-platform）                                          | 高性能、安全、跨平台                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| 瀏覽器解析       | `browser-history-parser` — 計劃獨立發布的 Rust crate                                                | 通用的瀏覽器歷史紀錄解析，可供社區使用                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| 前端             | React 19 + TypeScript + Vite                                                                        | 現代前端、型別安全                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| UI 元件 / 樣式   | shadcn/ui（Radix）+ Tailwind CSS 4 + `tw-animate-css`                                               | 2026-10 redesign 起；元件以 registry 原樣放在 `src/components/ui/`，token 在 `src/index.css`                                                                                                                                                                                                                                                                                                                                                                                   |
| 圖表             | EvilCharts（Recharts 3）+ 自製 heatmap                                                              | 用戶 2026-10 指定；EvilCharts 放在 `src/components/evilcharts/`，heatmap 在 `src/components/app/heatmap.tsx`                                                                                                                                                                                                                                                                                                                                                                   |
| 前端資料與互動   | TanStack Query + TanStack Virtual、react-router（hash）、cmdk、sonner、react-day-picker、streamdown | 查詢快取與統一失效、大列表虛擬化、⌘K、toast、日期範圍、Ask 的串流 markdown（`motion` 只給 EvilCharts 用）                                                                                                                                                                                                                                                                                                                                                                      |
| 字體             | Geist / Geist Mono（`@fontsource-variable`）                                                        | 打包 Latin variable font，CJK 交給系統；見 [typography-and-font-fallback.md](../design/typography-and-font-fallback.md)                                                                                                                                                                                                                                                                                                                                                        |
| 圖示             | lucide-react                                                                                        | shadcn 預設                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| 工具鏈           | Bun                                                                                                 | JS 側的包管理與腳本                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| C / C++ 原生依賴 | vcpkg manifest mode                                                                                 | 產品 native libraries 必須 project-scoped、pinned baseline、repo-local install，不靠全局 Homebrew / apt / pkg-config                                                                                                                                                                                                                                                                                                                                                           |
| 本地瀏覽器驗證   | Chrome + Playwright + feature-gated desktop bridge                                                  | 讓 AI agent / local QA 直接在瀏覽器驗證真實 Rust command surface                                                                                                                                                                                                                                                                                                                                                                                                               |
| 數據存儲         | SQLite storage planes（可選 SQLCipher 加密 canonical archive）                                      | 本地優先、20 年持久性                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| Secret storage   | `keyring-core` + platform-native stores                                                             | 保持 native keyring truth，避免把多餘的 fallback runtime 打進桌面 binary                                                                                                                                                                                                                                                                                                                                                                                                       |
| 全文搜尋         | SQLite FTS5 + ICU4X / OpenCC-asset lexical analyzer                                                 | 核心召回能力，不依賴外部服務；CJK gram / substring / bounded typo 召回不上 embedding                                                                                                                                                                                                                                                                                                                                                                                           |
| 洞察的中日文斷詞 | ICU4X `icu_segmenter`（`WordSegmenter::new_auto`）                                                  | 2026-10-09 起：搜尋詞的中文、日文按字典切詞（顯示與計數），比較兩次搜尋時再去掉虛詞、兩字一組（`deterministic-intelligence.md` §7）。Unicode Consortium，Unicode-3.0，與 `icu_normalizer` 同一套；新增 `icu_segmenter`、`icu_segmenter_data` 與 ICU4X 維護者的 `core_maths`。release 二進位增加約 2.4 MB（中日文字典與泰、寮、高棉、緬文的 LSTM；Linux x86_64，thin LTO，同樣的 release 設定下有用與沒用的差：2,728,112 對 338,328 bytes，其中共用的 ICU 程式本來就在 app 裡） |
| 向量 / 語義檢索  | 自製分段 int8 向量索引                                                                              | 寫在 `derived/semantic-index/`，不引入 LanceDB；optional、consent-gated（AI redesign 2026 交付）                                                                                                                                                                                                                                                                                                                                                                               |
| Embedding 引擎   | model2vec static（`safetensors` + `tokenizers` + `memmap2`）                                        | in-app 純 Rust 推理；content-hash dedup。矩陣 2026-10-16 起直接 mmap 唯讀映射，不再複製進記憶體（`memmap2`：已是 tantivy 的依賴、`safetensors` 文件推薦的讀法，維護者為 resvg / ttf-parser 作者）。candle Qwen3 層與 Metal GPU 層 2026-10-09 移除；2026-10-16 用戶權衡內建 transformer 後決定不內建推理引擎，contextual 模型走外部 embeddings 服務（[inapp-transformer-embedding-tradeoff.md](inapp-transformer-embedding-tradeoff.md)）                                       |
| AI 框架          | rig.rs（external transport）+ 自有 trait 邊界                                                       | rig 藏進 `LlmProvider`/`EmbeddingProvider` adapter；in-app embedding / vector / agent harness / code-mode 為自有實作                                                                                                                                                                                                                                                                                                                                                           |
| 對外 AI 介面     | rmcp（localhost stdio MCP server）                                                                  | opt-in、hard-default-OFF、read-only、audited；對外暴露同一條 bounded search                                                                                                                                                                                                                                                                                                                                                                                                    |
| 沙箱             | Wasmtime + Javy（code-mode）                                                                        | LLM 生成 JS 在零 ambient 權限沙箱跑只讀查詢；default-enabled，沙箱本身即安全邊界                                                                                                                                                                                                                                                                                                                                                                                               |
| AI 推理          | 本地推理（Ollama / LM Studio / in-app static embedding）或雲端 API                                  | 可選、可配置；in-app embedding 不依賴外部 server                                                                                                                                                                                                                                                                                                                                                                                                                               |
| 審計             | 本地 audit artifacts + optional Git history                                                         | 審計檔案不依賴使用者電腦安裝 Git；Git 可用時才提供額外可追溯性                                                                                                                                                                                                                                                                                                                                                                                                                 |

## 數據庫分層架構

正式的數據庫選型決策見 [database-selection-decision-2026-04-05.md](../database-selection-decision-2026-04-05.md)。核心原則：

- **Canonical archive：`archive/history-vault.sqlite` / SQLCipher** — 唯一的 source of truth。
- **全文召回：`derived/history-search.sqlite` + SQLite FTS5** — 核心功能，不是 AI 附件。M14 使用 ICU4X NFKC、官方 OpenCC 字典資產的繁簡 folding、lowercase / compact lexical normalization、unicode61 prefix FTS、CJK grams、trigram FTS、固定短別名 query expansion 與 bounded Rust-side typo fallback；OpenCC C++ library linking 仍只作 future toolchain-proof path，且必須先經過 [native-dependency-management.md](native-dependency-management.md) 的 vcpkg manifest contract。
- **Intelligence runtime：`derived/history-intelligence.sqlite`** — queue、deterministic read model、enrichment metadata 與 compact semantic metadata / rebuild accounting。向量 payload 不進 SQLite。
- **Agent / chat runtime：`derived/agent.sqlite`** — assistant conversations / messages 與 W-AI-7 agent run/step/citation trace。屬隱私敏感衍生面，**排除出 portable export**（chat transcript 留在來源機）。
- **向量 / 語義檢索：`derived/semantic-index/`** — 自製分段索引：一頁的文字一個 int8 向量，寫好的分段不再改，更新只寫新的一段，太多段時合併；存檔加密時用存檔的金鑰加密。可重建衍生狀態，**排除出 export bundle**；不連結 LanceDB / DataFusion，搜尋時每個向量都跟查詢算一次分。見 [semantic-index-control.md](semantic-index-control.md)。
- **重型分析：DuckDB（延後引入）** — 只在 SQLite 被證明不夠用時才加入，作為可重建的 analytics mart。

> **鐵律**：Canonical source of truth 永遠只在 `archive/history-vault.sqlite` 中。FTS、agent trace、chat transcript、deterministic projections、embedding、向量索引、topic cluster、生成摘要等都屬可刪除、可重建的衍生狀態，**永遠不寫進 canonical SQLCipher**。詳細的安全邊界與 threat model 見 [ai-security-posture.md](ai-security-posture.md)。

## AI 框架決策：rig.rs（external transport）+ 自有 trait 邊界

2026-10-15：`rig-core = "0.44"`，只開 `reqwest` / `rustls`，關閉預設功能（沒有使用
rig 的 derive 巨集）。只用 `Model::call` / `Model::stream` 的單輪 client；agent loop
仍由 PathKeep 管理。不送任何採樣參數（temperature、top_p、top_k 等）。OpenAI 相容與
Gemini 不送輸出 token 上限；Anthropic 必填的 `max_tokens` 由 rig 使用已知模型的最大輸出量，
未知模型則明確報錯，不猜上限。Context-fit 仍在本地預留回答空間，不把預留量送給服務。
同一次 run 的 reasoning 保留原始欄位與來源供 rig 回放，不改對話或 journal 的儲存格式。
rig 啟用 `serde_json/preserve_order`；visit / schema fingerprint 與 native / context evidence
在既有 JSON producer 明確排序，保留升級前的 identity bytes，不改 schema 或去重規則。

Agent 對話的程式庫啟用 `serde_json/arbitrary_precision`，讓工具紀錄裡超出 64 位元的整數與
長小數照原樣保留。Cargo 會把這個功能套到整個程式的 serde_json：從 JSON 文字直接讀進帶
`#[serde(flatten)]`、內部標籤或 untagged 的型別時，小數與超出 64 位元的整數會變成一個私有的
map，`f32` / `f64` 欄位讀不進去（一般整數不受影響）。這種型別要從文字讀回時，先讀成
`serde_json::Value` 再轉成型別。2026-12-07 發現洞察總覽的快照因此一直讀不回來：只要有
「中斷的習慣」，每次打開洞察都重算全部歷史。

> **2026-06 AI redesign 落地 note：** AI redesign 2026 program（W-AI-1..9）已交付並 reachable。rig 不再是「整個 AI 棧」，而是被藏進 `LlmProvider` / `EmbeddingProvider` adapter 的 external transport；in-app embedding（起初 candle，2026-10-09 起只剩 model2vec static）、向量盤（自製 `FlatVectorIndex`）、agent harness、code-mode 沙箱、MCP 對外面都是自有實作。下方的 supply-chain / packaging amendment 仍準確（記錄當時為何先移除 LanceDB），保留作歷史脈絡——但「optional AI deferred / no vector payload」這個 v0.1.0/v0.2.0 結論已被本 program 取代。

| 維度          | 說明                                                                                                       |
| ------------- | ---------------------------------------------------------------------------------------------------------- |
| 為什麼 rig.rs | Rust 原生 LLM/Embedding 框架，作 external chat / embedding transport，藏在自有 trait 後面                  |
| Embedding     | 雙 `EmbeddingProvider`：external（OpenAI-compatible `/v1/embeddings`）+ in-app model2vec static（純 Rust） |
| LLM           | external streaming chat（OpenAI-compatible / Anthropic / Google / Ollama / LM Studio）；驅動 agent 問答    |
| 向量存儲      | 自製分段 int8 向量索引（`derived/semantic-index/`），非 LanceDB                                            |

2026-04-07 implementation note：

- day-one provider matrix 採 request-format aware contract：OpenAI-compatible、Google、Ollama、LM Studio 同時支援 chat / embedding preset；Anthropic 目前只作 chat preset。
- semantic index 的 operational metadata 與 intelligence runtime state 不再回寫 canonical archive；它們進 `derived/history-intelligence.sqlite`，與 hot archive facts 隔離。
- 2026-04-29 amendment：v0.1.0 default build 已移除直接 LanceDB / DataFusion / tantivy 依賴，`RUSTSEC-2026-0002` 的 `lru 0.12.x` allowlist 同步刪除；future vector sidecar 重新開放前必須重跑 supply-chain / packaging evidence。
- 2026-04-21 follow-up：`rustls-webpki` 已升到 `0.103.13`，先前為 `0.103.10` 留下的 `RUSTSEC-2026-0098` / `RUSTSEC-2026-0099` supply-chain allowlist 已移除；目前的 security allowlist 只保留仍存在於實際依賴圖中的 advisories。
- 2026-11-20：`@dnd-kit/react` 0.5（前端，專案頁釘選的拖曳）。用 pointer 與鍵盤 sensor，不靠 HTML5 拖放：PathKeep 開著 Tauri 的檔案拖放（`src/features/backup/file-drop.ts`），這時 Windows 的 WebView2 不把 HTML5 拖放事件交給頁面。`@dnd-kit/core` 自 2024-12 沒有新版，作者在維護的是 `@dnd-kit/react`；同一個 repo 星數遠過門檻，主 agent 2026-11-20 核准。每個拖曳動作在選單裡也做得到。
- 2026-11-20：`pulldown-cmark` 0.13（`agent-history`，關掉預設 feature）。Agent 回覆是 Markdown，搜尋與摘要要比對畫面上看到的字，不是 `**`、`#` 這些符號，所以先用它把 Markdown 轉成純文字。它在供應鏈門檻以下（GitHub 約 2 千星），用戶 2026-11-20 同意加入；rustdoc、mdBook 都用它，MIT，純 Rust，帶進的 `bitflags`、`memchr`、`unicase` 原本就在 lockfile 裡、版本相同。
- 2026-10-29：`tauri-plugin-stronghold` 移除（註冊了卻沒有任何代碼或前端套件用它，用戶的資料夾裡也沒有 `vault.hold`），它帶進的 `crypto-bigint 0.5`（`RUSTSEC-2026-0387`）、bincode 1（`RUSTSEC-2025-0141`）一起離開依賴圖，allowlist 同步刪除。同日 tantivy 0.26.2 → 0.27.0（索引格式同為 7，舊索引照常打開）：帶進修好的 zstd 0.14.3 / zstd-safe 8.2（`RUSTSEC-2026-0391`、`0398`、`0403`）與 lru 0.18，`RUSTSEC-2026-0253` 的 allowlist 刪除。
- 2026-04-22 follow-up：`core2 0.4.0` 先前只以 cargo-audit `yanked` warning 出現，現在已升格成 `RUSTSEC-2026-0105` unmaintained advisory。它仍只經由 `libsodium-sys-stable -> libflate` 出現在 Stronghold build 依賴鏈裡；PathKeep 的 owned code surface 不直接依賴 `core2`，而 upstream 目前也尚未提供可直接替換的 maintained path，因此 allowlist 轉為 advisory 形式並保留 provenance。

2026-04-10 backend size audit note：

- macOS secret storage 現在直接接 `apple-native-keyring-store`；Windows / Linux / FreeBSD 則由各自的 native store crate 接到 `keyring-core` default store。桌面 app 不再透過 umbrella `keyring` crate 把未使用的 `db-keystore` / `turso` fallback 一起編進 macOS binary。
- release profile 現在固定使用 `strip = "symbols"`、`lto = "thin"`、`codegen-units = 1`。這不是用來掩飾依賴膨脹，而是把可裁切的 release metadata 與跨 crate dead code 真正裁掉。

2026-04-10 packaging boundary note：

- 使用者已在 2026-04-10 明確 sign off：default desktop build 維持把 optional AI / MCP / semantic runtime 與 archive / shell-critical flow 一起 shipping；`optional` 指 disabled-by-default + provider / consent gated，不是第一次使用時再安裝另一個 helper。
- 2026-04-29 v0.1.0 release amendment 覆蓋上面的 packaging 預期：AI / MCP / semantic runtime UI 先禁用，default build 不連結 LanceDB；future vector sidecar 仍需作為可重建 derived sidecar 重新驗證，而不能直接回填進 v0.1.0 release branch。
- 2026-05-10 v0.2.0 planning repair 確認 v0.2.0 仍不 shipping optional AI / MCP / semantic runtime / readable-content fetch；這些 blocker 全部移到 v0.3.0，default build 仍不連結 LanceDB / vector runtime。

2026-04-29 v0.1.0 release amendment：

- 經 real app testing，AI Assistant、embedding、semantic / hybrid search、MCP / skill artifacts、以及 readable webpage body fetch 皆未達 v0.1.0 可發佈標準。
- Default desktop build 暫時移除直接 `lancedb` / `lance` / `datafusion` 依賴；`vault-core::ai_sidecar` 保留 API-compatible stub，只回報 optional AI deferred / no vector payload。
- `rig-core`、AI config schema、以及 future-facing command type surface 暫時保留，避免把 v0.3 runtime rewrite 綁進 v0.2.0 release blocker。
- 這是 [ADR-009](decisions/009-default-desktop-optional-intelligence-shipping.md) 的 v0.1.0 amendment，並已被 2026-05-10 v0.2.0 planning repair 延續；未來若要在 v0.3 重新打開 AI / vector / readable-content shipping surface，需補新的 runtime truth、packaging、release-size 與 supply-chain evidence。

## 目標平台

- macOS（主要開發和測試平台）
- Windows 和 Linux（第一天做好 platform adapter 設計，後續補齊完整實機驗證）

2026-04-10 local automation note：

- `devtools-bridge` 是 **開發期 feature-gated surface**，只在 `bun run desktop:dev:bridge` 或 `tauri dev --features devtools-bridge` 時啟用。
- 這條 bridge 只把 typed desktop command facade 鏡射到 localhost，方便 Chrome / Playwright / CDP 調試；它不是 shipping API，也不應被當成 plugin sandbox 或 remote control surface。
- 2026-10 起沒有 browser-preview 假後端（官網 demo 例外，2026-11：`site/demo/` 的獨立建置重播從真後端錄下的回答，只給訪客試玩，見 `site/README.md`）。瀏覽器裡驗證 UI 用 `bun run dev:demo`（debug 後端 + dev bridge + 合成 Chrome×2 / Firefox 歷史，`--first-run --fresh` 從 onboarding 開始）；E2E 用 `bun run test:e2e`，同樣跑在真後端上，產物在 `artifacts/e2e/`。dev bridge 下沒有選單列圖示；`pathkeep://` 桌面事件由 bridge 的 `/events`（server-sent events）送到瀏覽器，前端用 `listenDesktopEvent` 在 Tauri 與 bridge 下聽同一個事件（2026-10-09 起；之前收不到，Ask 在 E2E 裡永遠停在「處理中」）。

2026-10 desktop integration note：開機時啟動、選單列 / 系統匣圖示與 `pathkeep://open-command-palette`、`pathkeep://backup-finished` 兩個事件見 [desktop-command-surface.md](desktop-command-surface.md)「Open at login 與選單列圖示（2026-10）」。

## Module Boundary

- crate / desktop facade 的責任切分見 [module-boundary-map.md](module-boundary-map.md)
- Tauri IPC draft surface 見 [desktop-command-surface.md](desktop-command-surface.md)
