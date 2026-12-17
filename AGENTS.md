# AGENTS.md — PathKeep

你是被派進來繼續工作的 AI coding agent。

PathKeep 是個跨平台 local-first 桌面應用，用於備份、聚合和分析瀏覽器的歷史記錄。
Tech: Tauri 2 + Rust + React 19 + TypeScript + Vite + Bun。

---

## 核心原則

1. **Trust & Transparency** — 所有操作走 PME（Preview → Manual → Execute），無黑盒。
2. **Data Sovereignty** — 數據不上雲；AI 用本地或用戶自配 provider。
3. **Performance is a constraint** — 兩端都要扛：後端在目標機 4 核 3GHz / 8GB RAM 上流暢支撐 1440 萬條歷史記錄與同量級一次性導入；前端任何時刻都流暢不卡、不凍結主線程。每段邏輯都要過：「1440 萬條時這會怎樣？」
4. **Intelligence is optional** — 核心功能（備份、瀏覽、搜索、洞察）不以用戶設了 LLM / Embedding 為前提，沒有它們照樣完整可用。有它們時可以提供沒有它們就做不到的功能與數據。
5. **i18n is a shipping contract** — 所有 user-visible copy（含 aria-label、空/錯/載入/禁用等非顯眼狀態）開發當下就交付 `en` / `zh-CN` / `zh-TW`。
6. **選長期最優解** — 避免臨時方案和過渡方案，不糊弄測試，不為省開發成本妥協。遷移成本、改動量、工作量都不是取捨理由，取捨只看結果好不好。代碼複雜度要控。不做工期或人力估計（永遠不準，偏差離譜）。
7. **Accepted docs 不可隨意推翻** — `docs/` 中確立的決策要推翻，需 trade-off 文檔 + 用戶明確同意。

---

## 設計哲學

**前端流暢度是硬指標**：UI 永遠不准凍結主線程——「整個 app 卡死十秒」是嚴重缺陷，不是可接受的代價。重活（解析、聚合、大量計算、大數據轉換）一律切出主線程或分片異步，畫面隨時可響應。重元素 / 頁面載入立即給 skeleton 或漸進式載入，~100ms 內必有視覺回饋，絕不留空白或凍結的 spinner。互動與轉場要有動畫、要順（目標 60fps）；生硬跳變、缺動畫視為缺陷而非預設。

**優雅高效、先量測再下結論**：代碼設計要優雅高效——避免無謂 re-render（穩定 key / ref、適度 memo）、大列表必虛擬化、render path 不放重計算、輸入用 debounce / throttle、避免 N+1 與全量掃描。性能敏感改動要 profiling（React Profiler / devtools / flamegraph）驗證後才宣稱「夠快」，不靠猜。

**構建可重現**：不依賴開發機全局 Homebrew / apt / winget。Native 依賴首選 Rust crate vendored/bundled（如 `rusqlite` 的 `bundled-sqlcipher-vendored-openssl`），次選 vcpkg manifest mode（`vcpkg.json`），都不行寫 ADR。帶 C/C++ 後端的 Rust crate 是標準做法，不需要額外審批。

**重活在本機跑，但磁碟很緊**：編譯、clippy、測試、E2E、benchmark 都在本機跑。本機磁碟放不下的（閒置機器上的完整 gate、14.4M benchmark）才用 boxd 遠端機器（用戶 2026-11-13 指定，取代 Modal；不再用 Modal）：照 `boxd-cli` skill 的生命週期規則，每台機器標明用途與租期，工作一結束就 park 或刪掉，不留任何東西在跑。開跑前看剩餘空間，build 產物保持精簡；工作告一段落、不再接著跑時清掉可重建的產物（`cargo clean`、`var/playwright` 的桌面 build、舊的 E2E 報告），接著做下一個 block 時留著，免得整個重編、寫更多 SSD。絕不刪用戶自己的東西來騰空間，要騰先問。

**供應鏈信任**：新依賴需用戶授權，除非 GitHub stars > 6k、維護者高信譽、或由知名組織維護。已經間接編進 app 的套件（在 `Cargo.lock` / `bun.lock` 裡、同一版本）改成直接依賴不算新依賴。不滿足門檻先寫風險評估等批准。已有的依賴跟著最新版升級，不為了「穩」停在舊版；要鎖舊版，在宣告旁寫明理由（已知回歸、上游 bug 與它的重現）。0.x 的 crate 寫 `"0.34.0"` 等於鎖在 0.34.x，升級要手動做。

**模塊小、職責清**：組件單一職責，大數據必虛擬化，業務邏輯不洩漏進 UI。檔案行數硬門檻與巨型檔案清單見 `repo-baseline.md`；重構 > 1000 行的檔案先做「審查階段」（架構地圖 / 拆分方案 / E2E 覆蓋確認）再動代碼。

**受保護的入口**：`src/main.tsx` 與 `src/lib/ipc/bridge.ts` 是 desktop contract / IPC 入口，改動需對齊既有 contract。前端只透過 `src/lib/backend-client/` 的 typed client 呼叫後端；測試與開發不用 browser-preview 假後端。官網 demo（`site/demo/`）是例外：獨立建置，重播從真後端錄下的回答，只給訪客試玩，不拿來驗證任何東西。demo 凍結在錄製時的版本，不隨每次發版重錄，只在畫面明顯改變或有值得展示的新功能時重錄（步驟見 `site/README.md`）。

**測試是契約**：權威 gate 是 `bun run check`，具體規則見 `quality-matrix.md`。不跑 mutation test，也不強制 100% 覆蓋率；測試以 E2E 為主：

- **E2E tests prove features.** Prefer them as the only testing mechanism, and use them to verify complex features in the real app. Pick a medium-to-hard scenario, not the simplest one that passes, because a half-built feature usually passes the happy path.
- **Test the real thing, not a spherical chicken.** Tests run in a separate environment that is otherwise real. An idealized mock lets every test pass while the product breaks the moment someone opens it.
- **Every E2E run ends with a verifiable, repeatable artifact.**
- **Don't write unit tests after the code.** Tests written afterward encode what the code does, not what it should do. When something truly has to be tested in isolation, first write down every way it could fail, then write the code. When that is: `quality-matrix.md` §什麼時候才寫 unit test.
- **Written for the people who maintain it.** Our code is read and maintained by people for years. Keep the architecture elegant, the code clean, and the whole system easy to maintain. Text, whether in docs, comments, or the UI, says things plainly, the way a person would. No AI slop.

**文檔跟著代碼走**：改功能更新 `docs/features/`，新技術決策更新 `docs/architecture/`。新模塊交付時附 doc comments——檔頭標明職責邊界（Responsibilities / Not responsible for），exported 符號說「為什麼存在」而非「做了什麼」。

**存檔會被別的版本打開**：任何會落到磁碟上的新檔案、新欄位或格式改動，動手前先答三題：已發布的舊版讀到它會怎樣；每個生命週期操作（打開、快照、還原、搬移、開關加密、刪除所有資料）會怎麼處理它；有人漏掉時哪個測試會紅。會動資料夾的新入口先過 `vault_core::admission`，並在 `root_admission` 測試加一列。規則在 `docs/architecture/archive-compatibility.md` 與 `archive-layout.md`。

**不對外**：不在任何第三方倉庫開 issue / PR / 留言，不以用戶名義聯絡任何外部服務，也不起草要送去上游的東西。依賴的 bug 記在本 repo（根本原因 + 最小重現），在自己的代碼裡繞過；唯一修法是改依賴本身時，先問用戶。

**Commit 說 Why**：Conventional Commits，subject ≤ 72 字。Body 必含動機與關鍵變化。

---

## 工作循環

### 開工

1. 讀 `docs/plan/STATUS.md`，找第一個 `[ ]` work block。
2. 只讀該 block「讀先」清單裡的文檔。清單不足先補讀再修文檔。
3. 執行整個 block。做的時候只跑跟改動有關的測試（那個 crate 的 Rust 測試、改到或新寫的 spec），commit 隨時可以做，不必先跑完整檢查：分支合併時提交歷史會 squash 或重整，逐個 commit 的檢查結果反正作廢。完整的 `bun run check` 在分支上該做的全部做完、要交出去之前跑一次；沒做完就跑，結果一定被之後的改動作廢（用戶 2026-11-27）。

### 收工

1. `STATUS.md`：`[ ]` → `[x]`。
2. Append 到 `CHANGELOG.md`。
3. 同步回寫相關 source docs（features / design / architecture / research-and-decisions）。
4. `STATUS.md` 清空時，從 `BACKLOG.md` 取最多 2 個未阻塞 block。

### 分支判斷

- 有 `[ ]` → 做。全完或空 → 從 `BACKLOG.md` 補。`[!]` → 跳。計劃外大工作 → 進 `BACKLOG.md`。

---

## 文檔地圖

| 文檔                                          | 用途                             |
| --------------------------------------------- | -------------------------------- |
| `docs/plan/STATUS.md`                         | 當前 work block（每次開工必讀）  |
| `docs/plan/BACKLOG.md`                        | 後續隊列 + blocked 標記          |
| `docs/plan/CHANGELOG.md`                      | 已完成日誌（append-only）        |
| `docs/plan/README.md`                         | 里程碑總覽                       |
| `docs/plan/program/research-and-decisions.md` | 未落地技術決策                   |
| `docs/plan/program/repo-baseline.md`          | 巨型檔案與 repo 問題追蹤         |
| `docs/plan/program/quality-matrix.md`         | blocking gate 權威定義           |
| `docs/vision-and-requirements.md`             | 產品定位                         |
| `docs/features/`                              | 功能規格                         |
| `docs/architecture/`                          | 技術原則、data model、tech stack |
| `docs/design/`                                | UX 原則、設計規範、tradeoff      |

**依工作類型補讀**：UI → `docs/design/` 核心四份（`ux-principles` / `screens-and-nav` / `ui-review-guardrails` / `design-tokens`）+ 相關 tradeoff；Rust → `docs/architecture/`；功能 → `docs/features/`。

---

## 命令速查

```sh
bun run check                             # 權威 gate（分支做完、交出去之前跑一次）
bun run check:base                        # 快速 triage（無 build / E2E）
bun run check:slow                        # supply-chain audit + platform tests
bun run desktop:dev                       # Tauri 桌面 app（開發版，用自己的資料夾，不開已安裝 app 的存檔）
bun run build                             # TS + Vite bundle
bun run verify                            # check + desktop release rehearsal
bun run test:e2e                          # E2E（真實 Rust 後端）；產物在 artifacts/e2e/
bun run dev:demo                          # 真實 app + 合成瀏覽器資料（--first-run --fresh 從 onboarding 開始）
bun run test:unit                         # Vitest（少量，非主要手段）
bun run format                            # Prettier
```

---

## 命名

- React component：`PascalCase`
- TS 工具/檔名：`kebab-case`
- Rust 模組/函數：`snake_case`

---

_Living document。發現過期或不準確就直接修 AGENTS.md 文件。_
