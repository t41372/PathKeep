# ARCHIVE — 歸檔（核心）

> 從 [vision-and-requirements.md](../vision-and-requirements.md) 抽出。Archive 是產品的根基，優先級高於所有其他功能。

---

## 0. 2026-10 介面對照

M18 redesign（2026-10-02）換掉了整個前端。下面各節的後端行為不變；提到舊頁面的地方，對照如下（畫面細節見 [screens-and-nav.md](../design/screens-and-nav.md)）：

| 舊頁面 / 名稱                                              | 現在在哪裡                                                                                                                                                                                            |
| ---------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Dashboard                                                  | Home                                                                                                                                                                                                  |
| Explorer                                                   | History                                                                                                                                                                                               |
| Onboarding 的 profile / storage / security / schedule 步驟 | Onboarding 七步：歡迎、瀏覽器、存放位置、加密、排程、AI、完成                                                                                                                                         |
| Scheduled Backup Settings（Schedule）                      | 設定 › 排程與背景工作 → 自動備份卡（預設、自訂間隔、預覽對話框、詳情 sheet）；每個空間的備份頁有一列自動備份，連到這張卡                                                                              |
| Import（Takeout）                                          | Backup → 匯入卡；近期匯入（Takeout 與瀏覽器檔案）在「最近的匯入」卡，復原 / 還原都先預覽該批                                                                                                          |
| Import（Browser Direct）                                   | Backup →「匯入瀏覽器歷史」卡（檔案或使用者資料夾 → 預覽新增 / 已有 → 匯入）                                                                                                                           |
| Audit Ledger / run detail                                  | Backup → 最近執行，點一列開側邊 sheet（摘要 / 檔案 / 警告）                                                                                                                                           |
| Jobs、sidebar footer 的背景工作條                          | Settings → Background work：暫停 / 恢復、同時執行數、洞察佇列與搜尋索引 / 助理佇列（最近工作、進度、錯誤、重試 / 取消）、網頁摘要、連結預覽；手動備份進度仍在 Backup 頂端，Takeout 匯入進度在匯入卡內 |
| Security                                                   | Settings → Security                                                                                                                                                                                   |
| Settings → Data migration                                  | Settings → Storage →「搬到另一台電腦」（`.pathkeep` 檔）                                                                                                                                              |
| Settings → Data →「刪除所有資料」                          | Settings → Storage →「刪除所有資料」                                                                                                                                                                  |
| Maintenance（retention、doctor、更新、log）                | Settings → Storage「釋放空間」；Settings → About 的「檢查存檔」、更新、記錄檔與當機報告路徑（開啟 / 複製）、「複製診斷資訊」；「重建洞察」與 derived state 在 Settings → Background work              |
| App Lock 面板                                              | Settings → Security 的「App Lock」分組                                                                                                                                                                |

### 已接受要求中 2026-10 介面沒有做到的

以下要求沒有被改掉，只是新介面還沒做到；要補還是要改需求，需要用戶決定：

- §1 Onboarding 沒有「離開設定」：archive 建立前沒有主畫面可去，關掉 app 下次回到 onboarding（瀏覽器選擇已存）。
- §2 排程：自訂間隔的單位是分鐘 / 小時 / 天，範圍 1 分鐘到 30 天（後端 `preview_schedule` 也只接受這個範圍）；上限 30 天是用戶 2026-10-10 決定保留的（[backup-interval-tradeoff.md](../design/backup-interval-tradeoff.md)）。
- §3 匯入後的 Jobs / sidebar 進度與「第二個寫入任務連到現有任務」：沒有 Jobs 頁；手動備份由 `BackupRunnerProvider` 保證同時只有一個。
- §4 匯出：只有整個歷史一個檔，沒有 profile / 時間 / domain / query 篩選。
- §5 rekey 後的 review：Backup → 最近執行的 sheet 摘要頁標出安全副本並可開啟 / 複製；Settings → Security 不顯示最近一次 rekey 的時間、run id 與安全副本路徑（鎖定時也要保留）。
- §6 Audit：沒有 snapshot_restore（checkpoint replay）的介面。（manifest / artifact 路徑與「摘要 / 檔案 / 警告」分頁已在 Backup → 最近執行；log / crash report 路徑已在 Settings → About，2026-10-04。）
- §7 derived-state 面板（2026-10-04 起在 Settings → Background work）：有 module 版本、freshness（最新 / 已過期 / 尚未建立，含過期原因）、上次建立時間、queue、plugin 的已存筆數與上次執行 / 錯誤、rebuild 與 clear（先用 `preview_clear_derived_intelligence` 列出會刪的筆數）。沒有：plugin 版本（後端 `EnrichmentPluginStatus` 沒有版本欄位）、derived tables 的 storage impact 與 latest growth signal、個別 plugin 開關（`enrichmentPlugins` 設定仍在，介面沒有）。

---

## 1. 增量備份

**作為**用戶，**我想要**定期自動備份我所有瀏覽器的歷史紀錄，**以便**我的歷史紀錄不會因為瀏覽器的過期策略而丟失。

### 需求要點

- 支援自動發現本機安裝的瀏覽器和 profiles。
  - 同一瀏覽器的兩個安裝即使都叫 Default，也能個別選取和備份。更改顯示名稱或暫時移走其中一個，不會把它的造訪記到另一個設定檔。
  - Linux 的 Firefox 會讀取舊目錄和 XDG 設定目錄各自登記的設定檔。Windows 支援 Microsoft Store 版 Firefox，Linux 支援 Snap Chromium。Safari 保留預設歷史紀錄，也列出各設定檔；即使讀不到名稱，仍可用目錄識別並選取。
  - 對外公開承諾目前包含 `Google Chrome`、`Microsoft Edge` / `Microsoft Edge Dev`、`Firefox`、macOS 上的 `ChatGPT Atlas` browser-history profile、macOS 上的 `Perplexity Comet` browser-history profile，以及 macOS 上已授權 Full Disk Access 的 `Safari` 基礎支持。
  - `Google Chrome` 與 `Microsoft Edge` 的 `Favicons` sidecar 屬正式 backup 範圍；History 的列表與詳情面板會顯示 archive 中已保存的 favicon（沒有時顯示網域首字母色塊）。
  - `Microsoft Edge` / `Microsoft Edge Dev` 使用 Chromium parser；discovery 進入的 profile 必須保留 Edge product metadata，不能在 archive/source-profile 或 Browser Direct review 中退回 generic `Google Chrome`。
  - `Firefox` 使用 `places.sqlite` history-only baseline；backup 與 Browser Direct 都要保留 visits / URLs、source evidence、batch rollback / restore，但不偽造 Favicons、downloads 或 keyword-search sidecars。
  - `ChatGPT Atlas` 只承諾 browser-history profile：`~/Library/Application Support/com.openai.atlas/browser-data/host/<profile>/History` 與 Chromium sidecars such as `Favicons`；不得導入 Atlas workspace data、chats、tabs、bookmarks 或 suggestions。
  - `Perplexity Comet` 只承諾 browser-history profile：`~/Library/Application Support/Comet/<profile>/History` 與 Chromium sidecars such as `Favicons`；不得導入 Comet AI memory、Perplexity account / workspace data、chats、tabs、bookmarks 或 suggestions。
  - Safari 為基礎支持：profile 會被偵測並保留在 UI 中；若缺少 Full Disk Access，必須顯示 needs-access guidance，而不是把 profile 靜默隱藏；backup 執行時若 Safari staging 才發現權限不足，必須以 profile-level warning 略過 Safari，不能回滾其他已可讀 profile 的備份結果。
  - Safari / Firefox richer favicon coverage 仍保持 deferred follow-up；day-one archive / Explorer truth 只承諾 history baseline，不假裝 `History.db` 或 `places.sqlite` 已自帶完整 icon payload。
  - 其他 Chromium / Firefox-family adapter 可以繼續保留實作與 discovery，但在補齊獨立驗證 evidence 前，不應被寫進 README / onboarding / release docs 的 public support promise。
  - browser support 的 promotion 規則以 [browser-support-and-adapter-playbook.md](../architecture/browser-support-and-adapter-playbook.md) 為準：discovery、parser / ingest、caveat copy、tests 與 local validation evidence 全齊後，才可升級成公開承諾。
- **Profile 選擇是備份的入口**：
  - 用戶在 UI 中看到所有被發現的瀏覽器和 profiles，以勾選的方式選擇要備份哪些。
  - 交互清晰：選中/未選中狀態有明顯視覺差異和動畫反饋。
  - **未被選中的 profile 不會被備份**，無論是手動備份還是排程自動備份。
  - 排程自動備份只會處理用戶明確勾選過的 profiles。
  - 用戶可以隨時調整選擇，新增或移除要備份的 profiles。
  - Backup → 來源列出這次找到的設定檔，加上每個已選、這次沒找到的設定檔（`source-list.ts`）。已選的設定檔依後端的 `selectedBrowserSources` 顯示：可讀是「正常」；這台電腦上沒有了，就用最後知道的名稱留在它的瀏覽器下，寫「這台電腦上找不到它，已經存下的仍在存檔裡」，開關可以關、不能開；PathKeep 沒有權限讀取時，macOS 上不分瀏覽器都寫要「完全取用磁碟」權限，其他系統寫出讀不了的資料夾。清單上方一則說明寫出每個被擋住的瀏覽器，包括整個資料夾都讀不到、列不出設定檔的；macOS 附「授權…」與「再檢查一次」，其他系統附「重新掃描」。「授權…」打開授權步驟（`full-disk-access-guide.tsx`，首次設定、首頁、備份細節也用同一個）：macOS 27.3 起 Apple 不再支援直接打開「完全取用磁碟」那一頁的連結，只會停在上一層，加入 App 時又多了一道警告，建議使用者改選幾個檔案夾，那樣不夠。步驟寫明在哪裡、選哪個按鈕；中文介面同時寫系統的英文名稱，因為 macOS 的語言可能和 PathKeep 不同。點回 PathKeep 不會關掉它。macOS 沒有「完全取用磁碟」權限時擋的不只 Safari，Chrome、Edge、Firefox 的資料夾一樣讀不到（`refusedBrowsers`）。首頁的提醒同樣寫出是哪些瀏覽器，只算已選的設定檔和整個讀不到的資料夾；這次判斷不了寫「這次沒能檢查它」。沒選、找到了卻沒有歷史檔的設定檔照舊收在最後的「沒有瀏覽紀錄」一組，開關不能開。
  - 掃描讀不了某個瀏覽器的資料夾、又沒有哪一列能說明時，在那個瀏覽器下面多一行灰字寫出資料夾（裡面的設定檔可能沒列出來）；不另外發 app 層級的提醒，首頁也不提。探索結果和介面都不改動已存的選擇，只有使用者按開關才會改。
- 備份流程：
  1. 對瀏覽器的 History / Favicons SQLite 做一致性 snapshot，寫到 staging 區；優先使用 SQLite Backup API。Chrome 與桌面版 Firefox 執行時一直鎖著自己的歷史檔，Backup API 拿不到鎖，所以瀏覽器開著時讀的是直接複製的檔案（連同 journal / WAL）：複製前後比對主檔、WAL、journal 的大小與修改時間，複製期間瀏覽器寫過就重新複製，一直在寫就這次不讀這個 profile（`partial`），下次再試。
  2. 直接複製的副本在 staging 上把 journal / WAL 併回主檔。備份不做 `PRAGMA quick_check`（它讀每一頁，1440 萬筆時太慢）；使用者匯入的瀏覽器檔案在直接複製後會做。
  3. 解析並寫入 archive 數據庫。
  4. 無法讀取的 profile 仍保留在 onboarding 與 Backup 的來源清單中，並附帶權限或支援限制說明。
- Staging / raw-source checkpoint 的實際檔案或目錄名稱不得直接使用 raw `profile_id`；`firefox:default-release`、`chrome:Default` 這類 ID 必須在檔案系統邊界轉成可逆的 Windows-safe path segment，archive metadata / UI / selected profile contract 則繼續保留原始 ID。
- M1 的 day-one onboarding 必須先把 storage path、browser detection、security choice、schedule preview 和 first backup boundary 全部展示出來，再允許任何 mutating run。
- Onboarding 的 schedule step 必須能選擇備份間隔，並讓使用者明確選擇「setup 完成時安裝 native schedule」或「先跳過」。Install happy path 在 archive 初始化 / keyring setup 完成後才呼叫既有 `apply_schedule`；skip path（2026-10：排程步驟的「略過」或選「手動」）只前進，之後可在 Backup → 自動備份開啟，不得呼叫 `apply_schedule`、`remove_schedule`、`repair_schedule` 或其他 scheduler mutation。
- Onboarding / Dashboard 的 profile boundary surface 必須誠實顯示 browser-retention reality：本地瀏覽器歷史可能在 PathKeep 下次 backup 前就被瀏覽器策略或使用者清除；只有成功寫進 archive 之後，PathKeep 才提供 append-only 的長期保存。
- Onboarding 不是陷阱頁：使用者可以在 setup 中途明確退出，PathKeep 會保留目前已選的 archive 選項，之後可從 Dashboard / Settings 回來繼續。
- Onboarding / first import 的 execute step 必須先讓 overlay repaint，再開始真正的 archive init / import / backup work；背景計算再重，也不能把 loading 動畫整段凍住到最後一幀才一次補完。
- 備份是**增量的**：只新增/更新有變化的記錄。瀏覽器的列號不是造訪的身分（Chrome 清除全部紀錄或重建損壞的檔案後從 1 重新編號，Firefox 把刪掉的列號給下一筆），造訪以設定檔、完整網址和瀏覽器自己的時間（不失精度）認定。每次備份讀上次讀到的那一列之後的列，再加最近 24 小時（Chrome 在分頁關掉時才寫停留時間）；先確認那一列還是同一筆造訪，不是就整個檔案重讀。第一次備份、更新後的第一次、每週一次也整個重讀。細節見 [backup-integrity.md](../architecture/backup-integrity.md)。
- Archive 是 **append-only** 的：即使瀏覽器端的紀錄已過期或被手動刪除，archive 中的歷史紀錄永不刪除。
- 對於會變動的記錄（如 URL metadata），採用 row versioning，保留所有歷史版本。
- 原始來源數據採 **checkpoint-first**：保留 source checkpoint、schema 指紋、瀏覽器版本、run ID 與 manifest trace，不再把每筆來源 row 的完整 JSON payload 長期熱存在 canonical archive。
- 備份不讀取正在運行的瀏覽器的 live 數據庫 — 一律先複製到 staging。
- 完整重讀會補上沒有日期的圖示對應。網站圖示優先採用首頁圖示，其次採用最多不同頁面使用的圖示；同一頁重複更新圖示只算一票。
- 原始 checkpoint 的檔案與目錄完成平台提供的同步後才會登記。同步失敗時保留前一次成功時間。
- 重開 checkpoint 時沿用瀏覽器探索的產品名稱。即使設定檔列已不在存檔內，Edge Dev 的備份仍顯示為 Microsoft Edge Dev。

### 重複處理

- 增量備份的核心挑戰是去重。
- canonical facts 的去重以來源主鍵 / canonical identity / payload hash 組合處理；search / intelligence / semantic 都是後續 projection，不參與 source-of-truth dedupe。
- 多次導入相同數據不會產生重複記錄。同一次讀到的同網址、同時間的列是同一筆造訪（重新導向的各步共用一個時間）；Firefox Sync 送回、時間被截到毫秒的副本也算同一筆。搜尋詞跟著頁面的網址，下載以 guid 認定。

### 完整性與部分完成

- 有一處瀏覽器目錄讀不到時，仍備份其他選到且可讀的設定檔。探索結果會指出阻擋的目錄，Safari 的歷史檔遭拒絕時保留預期路徑。探索找到設定檔時，快照會分別回報成功的探索結果與各來源的錯誤。
- 每個已選來源都會回報是否可讀、已確認遺失、遭拒或仍無法判定，並附上已知的名稱。查詢狀態會保留原本的選取和歷史筆數。
- 存檔狀態分別記錄最近一次瀏覽備份的結果、結束時間，以及最近一次完整成功的時間。排程略過這次備份或其他資料類型備份成功時，仍可讀到前一次瀏覽備份的結果。
- 首頁的備份膠囊照最近一次結束的瀏覽備份（`archiveStatus.lastFinishedBackup`）寫：成功是「N 分鐘前已備份」，部分完成、失敗、中途停止各有自己的說法（失敗是紅點，其餘不完整是橘點）；不是完整成功時，下面一行寫上次完整備份的時間，或還沒有完整的備份。之前只看最近一次成功，成功之後的部分完成或失敗看起來仍然沒事。
- 手動備份先定下這次備份自己的結果（通知、run 的詳情連結、交給呼叫者的報告），再重新整理畫面；重新整理失敗只另外跳一則「備份已儲存，但視窗沒有更新」，附同一個 run 的詳情，不會把存好的備份說成失敗。

- 每個選定的 profile 都有結果：完成、讀不到（找不到或沒有權限，`unavailable`）、讀到一半停了（`failed`，停之前讀到的都已保存）。全部完成是 `success`；備份有跑完但有 profile 沒完成是 `partial`；只有備份本身出錯（存檔、磁碟、鎖）才是 `failed`，保留原本的錯誤。選定範圍裡一個 profile 都沒有是 `backup-no-profiles` 錯誤，不是讀了零筆的成功。
- 瀏覽器自己也顯示不了的列（頁面那一列已經不在、沒有網址）沒有東西可存：在備註裡按 profile 算出筆數，run 仍然是 `success`。
- 瀏覽器重新編號時，那次備份整個重讀並在備註說明（`source-ids-reset`）。
- 至少一個 profile 讀完的 `partial` 會推進排程的 due 時鐘（不會每次檢查都重讀）；所有 profile 都失敗或打不開、什麼都沒存的 `partial` 不推進，下一次排程照樣再試；健康狀態與「上次成功備份」只看 `success`。首次備份遇到 `partial` 照樣完成、顯示說明，Safari 的「完全取用磁碟」提示讀 profile 的結果碼，不比對英文句子。
- v1 存檔已經造成的錯綁（被重用的列號改掉網址的 URL 列、v1 忽略掉而瀏覽器已經不在的造訪）不修：沒有紀錄能說哪個才對。
- 需要考慮的邊緣案例：
  - 同一 URL 在不同 profiles 下的 visit 是獨立的。
  - 同一 URL 在不同時間點的 visit 是獨立事件。
  - Chrome 的 `urls` 表中同一 URL 的 metadata 可能變化（如 title 更新），這些變化應作為新 version 保存。

### 瀏覽器版本追蹤與前向兼容

- Chromium 舊版缺少選用的造訪欄位時，備份仍保存網址和造訪時間。新版的原始造訪欄位會連同網頁資料保存，重讀相同的紀錄不會增加一份原始資料。

我們的目標是**永遠跟進最新版本的瀏覽器**，盡可能從中獲取最多信息，同時**保持對舊版瀏覽器數據格式的向後兼容**。

- **主動追蹤瀏覽器更新**：每個主要瀏覽器的新版本發布時，檢查其 History / Favicons 數據庫的 schema 是否有變化。如果有新增的表或欄位，評估是否應該捕獲。
- **深度研究瀏覽器數據**：在實現各瀏覽器的 parser 時，不要只看「最小可用的 visits + urls 表」，而是要**深入研究最新版本能給我們的所有東西**。例如：
  - Chrome 近期新增了歷史紀錄分組（history clusters / journey）功能，相關數據已反映在 History DB 中。我們應該理解並捕獲這些 cluster 信息。
  - Chrome 的 `segments`、`segment_usage` 表記錄了用戶最常訪問的網站排名。
  - Chrome 的 `content_annotations` 和 `context_annotations` 表可能包含頁面內容摘要和上下文信息。
  - Firefox 的 `moz_origins`、`moz_meta` 等表包含額外的元數據。
  - 每個瀏覽器都可能有我們尚未利用的有價值數據。
- **向後兼容**：parser 必須能處理舊版瀏覽器的數據格式。新欄位或新表不存在時，gracefully degrade — 只是少了一些信息，不會導致備份失敗。
- **Schema 指紋**：每次備份記錄來源數據庫的完整 schema 指紋，當偵測到 schema 變更時觸發原生快照保存。
- **Raw capture 保底**：即使 parser 不認識某些新表或新欄位，raw capture 層仍會把所有原始數據落盤，確保不會因為 parser 更新滯後而丟失信息。
- canonical archive 的 run ledger 使用共用 `runs` 表；backup、import、rollback、restore、doctor、snapshot restore 都要帶上 `run_id` 與 artifact 關聯。
- rollback 採 soft-hide visibility：user-visible facts 以 `reverted_at` / `reverted_by_run_id` 隱藏，checkpoint / manifests / snapshots 保持 immutable。
- canonical archive 已和 keyword recall / intelligence runtime 拆成不同 storage plane；canonical archive 只保留 source-of-truth facts 與 immutable audit facts，rebuildable search / intelligence / semantic state 全部留在 derived/search/intelligence/sidecars。
- import batch 的 un-revert / restore 必須留下獨立 `restore` run，而不是繼續冒充 `rollback`；`snapshot_restore` 則保留給未來真正的 archive snapshot restore flow。
- v1 shipping 的 `snapshot_restore` 是 **checkpoint replay**：使用者從 Audit review 一個已保存的 browser source checkpoint（`raw-source-checkpoint`）做 Preview / Execute，PathKeep 會把該 checkpoint 重新 ingest 回 canonical archive，留下獨立 `snapshot_restore` run 與 artifact 關聯；既有可見 facts 不會因為 restore 被 destructive 覆寫，已有的造訪由事件身分（網址加瀏覽器時間）認出，不再多一份。
- rekey flow 產生的 archive safety snapshot file 也必須寫進 audit / security summary，保留 open / copy path 與 manifest / run detail；但若該 snapshot 需要舊的 database key，v1 仍保持 manual-first recovery，而不是假裝任何 archive file snapshot 都能自動 replay。

---

## 2. 排程

**作為**用戶，**我想要**設定自動備份的排程，**以便**不需要手動記得去備份。

### 需求要點

- 使用 OS 原生排程機制，不依賴 app 常駐運行：
  - macOS：LaunchAgent（`RunAtLoad=true` + 固定週期檢查）
  - Windows：Task Scheduler 的 `DisallowStartIfOnBatteries` 與 `StopIfGoingOnBatteries` 都設為 `false`，使用電池時可以啟動備份，拔掉電源也會繼續。舊排程省略任一欄位時，Windows 預設為 `true`，Backup 會顯示既有的排程不符問題，可重新安裝修復。
  - Linux：systemd user timer（支援 persistent timer）。AppImage 版執行 AppImage 檔案，參數為 `--worker backup --due-only`。
- 預設邏輯：原生排程器按備份間隔與健康檢查間隔的較小者喚醒。`--due-only` 從上次計入排程的備份開始時計算，經過「備份間隔減去平台實際喚醒間隔的一半」就執行，讓備份落在最接近到期時間的喚醒，也容得下啟動時間的差異；備份本身花多久不會拉長下次的間隔。`success` 與至少一個 profile 讀完的 `partial` 都計入，手動備份也一樣。
- 顯示的「下次備份」由 Rust 以同一個 due 時鐘估算，沿 ledger 最新喚醒的實際間隔格線找下一個到期喚醒；沒有 ledger 時以安裝時間作起點，再沒有才用計入的備份開始時間加間隔，完全沒有紀錄時用現在加一個喚醒間隔；前端只按整個喚醒間隔推進過期快取。登入會重設格線，睡眠也會移動它，因此顯示的是預估時間。
- 每一次原生排程喚醒都是 first-class **schedule attempt**。attempt 必須在讀取 config、keyring 或 archive 之前先落到 archive-independent、crash-safe、bounded 的本機 ledger，並以 typed outcome 區分 `running`、`success`、`partial`、`skipped-not-due`、`deferred-lock`、`failed` 與中斷後復原出的 `interrupted`。不能把 skip / defer / pre-archive failure 只寫進 stdout/stderr。
- Schedule health 只能以 scheduled attempt / scheduled success 判斷；手動 backup success 不得冒充排程成功或清除排程 failure/overdue warning。Native artifact 已安裝只代表「排程存在」，不代表 worker 已健康完成。
- 未完成、失敗與中斷的警告取最新一次備份結果（`success` / `partial` / `failed` / `interrupted`），略過尚無備份結果的喚醒（`running` / `skipped-not-due` / `deferred-lock`）；真正的排程成功才清除警告，更早的部分完成不會再出現。「排程已經停了」仍看每次喚醒，因為「還沒到時間」也證明排程器有啟動 worker。
- 除 AppImage 版外，native scheduler 直接執行隨 app bundle 發佈的 `pathkeep-worker` sidecar，避免 GUI lifecycle / Dock activation，並讓 native host 取得真正的 worker exit code。Durable attempt outcome 仍是產品內健康狀態的 source of truth；任何 launcher / host 的 `0` 都不能單獨充當 backup success。
- Settings、Onboarding 與 Schedule 都必須把 browser discovery 的 permission / discovery failure 視為 blocked 或 degraded state；不得把它渲染成空白 profile 清單。Full Disk Access case 必須說明影響、提供授權步驟與打開 System Settings 的按鈕、重新偵測，以及任何 launcher failure 的可見 diagnostic。
- Reinstall / update schedule 是以**執行當下**的 current build + current config 重新產生 plan 的 reconciliation，不得重播 route cache 的舊 plan。若無法卸載仍 loaded 的既有 LaunchAgent，apply 必須失敗並回傳 `launchctl` evidence，不得宣稱已修復。
- **預設每小時備份**（onboarding 預先選好，新安裝的 config 也是）。快捷是每小時 / 每 6 小時 / 每天；自訂以分鐘、小時或天輸入整數，1 分鐘到 30 天。（2026-10-10 用戶決定照 v0.4，取代原本的「預設 12 小時、6 / 12 / 24 / 72 小時快捷、沒有上限」，見 [backup-interval-tradeoff.md](../design/backup-interval-tradeoff.md)。）
- 「沒有一直開機也能補跑」：開機/登入後，如果距離上次備份已超時，自動補跑。
- 排程的設定走 Preview/Manual/Execute 流程：
  - 用戶能看到將要安裝的 plist / XML / service 文件的內容。
  - 用戶能選擇手動複製並安裝，或讓 app 代為安裝。
  - Backup 的自動備份卡必須由 state machine 驅動，只顯示當前狀態可用的主要操作；`CHECKING`、`NOT_INSTALLED`、`INSTALLED_OK`、`INSTALLED_WARN`、`INSTALLED_ERROR` 不得同時把所有 install/remove/repair 操作攤開。
  - Backup 的自動備份卡必須把 interval selection、current config/status、install/update CTA、remove CTA、repair CTA 與 legacy/error attention state 放在第一層；Preview / Manual / Execute / Verify 的資訊改為 state-local details，不再是常駐主架構。
  - 如果使用者在已安裝狀態修改備份間隔，UI 必須顯示 explicit update/install action；native apply 可沿用目前 overwrite 行為。
  - 如果原生排程已安裝，Schedule 頁也必須提供明確的移除 / 解除安裝 CTA，而不是要求使用者自己回到系統資料夾手動刪檔。
  - 安裝結果記入審計日誌，並透過 inline progress / success / failure result 回到 UI。
  - 移除 / 解除安裝同樣要留下 verify 訊號與 audit artifact，讓使用者能確認 PathKeep 實際移除了哪些檔案。
  - 已知 legacy scheduler conflict 必須透過使用者明確點擊 `repair_schedule` 才能自動修復；不得在 status detection、install 或 remove 中靜默清理 legacy tasks。
- Dashboard / Settings / Schedule 必須共享平台 capability 與 troubleshooting 語法，至少能清楚暴露 manual-review、mismatch、legacy install、permission warning 等狀態，並直接引導回排程頁修復。（v0.4：Home 的警告列與 Backup 的自動備份卡用同一組排程器回報的問題與文字，Home 的連到 Backup；另有「已經停了」：安裝了，但系統超過三次檢查都沒啟動 PathKeep。電腦醒來或開機後 15 分鐘內，「已經停了」與「中途停止」都不報：睡著時什麼都不會跑，醒來時 launchd 會補跑錯過的工作，Task Scheduler 可能要幾分鐘；讀不到醒來時間就照常報。）
- Settings 的 independent support inspections（schedule / keyring / security）失敗時，必須在 Settings 本身留下可見 failure + retry，不能用 `null` status 偽裝成沒有問題。
- Schedule 的 Verify surface 必須直接列出 install state、detected files、typed issues、verification checks、latest audit artifact 與最近一次 apply / remove / repair 結果，避免 verify 只剩一段模糊狀態字串或 raw backend English warning。
- 2026-10 介面：Backup → 自動備份卡有每小時 / 每 6 小時 / 每天 / 自訂 / 關。選任何間隔、關閉、重新安裝或移除舊版工作都先開對話框：安裝類顯示 `preview_schedule`（帶 `dueAfterHours`，不寫 config）產生的完整 plist / XML / systemd 檔與存放位置，關閉類列出會移除的檔案；按下確認才存間隔並 `apply_schedule` 剛才顯示的那份 plan。關閉不改存下的間隔。「詳情」sheet 是 Verify：檢查項（後端 `schedule.verify*` key 的在地化文字）、問題（`schedule.issue*`）、找到的檔案、最近一次變更（`lastAction`，讀最新的 `audit/scheduler/*.json`，含寫入 / 移除的檔案與記錄檔路徑；舊記錄沒有結果欄位時顯示「沒有記錄結果」）、最近的自動執行、手動步驟（`schedule.manual*`，檔案與指令都可複製）。Linux 卡片直接顯示手動步驟，選間隔只存設定。
- 每次排程都等它啟動的兩種備份結束，詳情保留各自的結果與收據。有資料存好或確認過，也有沒存到的資料時，這次排程記為部分完成。
- 畫面上：「詳情」的最近的自動執行，每一次下面各列一行 `{類型}：{結果}`（`kindResults`）。結果照那一種類型自己的：已備份、備份未完成、失敗、中途停止、還沒到時間、等待另一個備份；`already-running` 寫 `另一個備份已經在備份它`（另一個請求在備份這種類型，不是失敗），關著的寫 `關著`、暫停中的寫 `暫停中`，其他略過的寫 `略過了`。舊版留下、沒有分類型的紀錄只有那一行總結果。
- 上次自動備份的問題屬於某一種類型時（`issues[].kind`），詳情的「問題」和每個空間第一頁的提醒都寫出是哪一種：`瀏覽紀錄上次的自動備份未完成`、`Agent 對話上次的自動備份失敗`、`…中途停止`。Agent 對話未完成時說明改成 `有些 Agent 對話沒有存下來。已經存下的都還在。`，失敗時後果改成 `修好之前，新的對話不會被儲存。記錄檔裡有原因。`；其餘沿用後端的說明。兩種類型可以同時有同一個問題，各算一則。沒有類型的問題照後端的 key 寫，跟以前一樣。
- 自動備份卡的 `上次自動備份` 寫的是最近一次真的備份了這種類型的自動備份（`recentAttempts` 裡第一個有它結果、不是沒到時間或還在跑的那次），不是最後一次成功的時間：沒有全部做完、失敗或中途停止時，時間後面寫 `沒有全部做完`／`失敗`／`中途停止`，旁邊 `查看` 打開那次備份（存檔裡還有那次備份才有這個按鈕），下一行 `上次完整的自動備份` 寫 `lastScheduledSuccessByKind` 裡的時間（沒有就寫 `還沒有`）。原本只寫最後一次成功的時間，首頁說沒做完、按鈕帶到這裡卻像一切正常（使用者 2026-12-19）。兩種類型都開著時分成兩種類型各自的幾行；紀錄裡還沒有分類型時寫 `lastScheduledSuccessAt`。
- 選單列的狀態行（`desktop_integration/copy.rs` 的 `status_text`：`Backup incomplete` / `Backup failed` 等）在 Rust 那邊寫，不跟前端的文案走，現在不寫是哪一種類型。
- Agent 備份會另列兩次讀取時都在變動的檔案。只存在這類延後項目時，排程仍可成功完成。
- 來源消失時，已存的對話仍可閱讀。只有在原目錄中確認找不到該檔案，才把它標為已移除。
- 在 Windows 上只核准 Claude CLI 時，這次備份只讀它的資料夾。商店版 Desktop 裡的本機對話可以另選。
- Windows 備份會把工具記下的普通磁碟機路徑與核准目錄逐段比對，並從該目錄開啟附件。
- 確認對話只在末尾新增內容時，新版本沿用舊版本已存的附件。
- 復原搬入以整個對話家族計數。執行時重新確認成員，安全副本和垃圾桶包含同一批可復原的對話。
- 新版解析讓對話換了識別碼時，搬入紀錄跟著新識別碼走。手動重新解析在發布後被停止，仍會先記好新識別碼。備份中途停止或程式當掉而沒記到的，下次開啟時補上（拆分與合併等下次備份）；補上之前，這段對話不能被任何一筆搬入的復原移到垃圾桶，包括較早指向同一識別碼的那筆。
- 背景重新解析只使用已存的對話和附件。不會增加備份紀錄或改變上次成功時間。
- 對話匯出的 HTML 會從存檔讀取工具結果裡的圖片，並連同工具步驟一起保存。
- DeepSeek 物件名稱和實際內容不符時，原始檔仍保留為證據。只有核對過的版本能作為對話附件。
- 直接選取 Codex 的現用或封存歷史目錄時，預覽和執行採用相同的歷史檔篩選條件。
- App 的「開機啟動」（autostart）和備份排程是兩件分開的事。排程靠 `pathkeep-worker`，app 沒開也會跑；開機啟動只是讓 app 本身在登入時出現在選單列，見下方「開機啟動與選單列圖示」。
- 2026-04-29 scheduled-backup state-machine truth：如果 macOS 存在 known pre-rename LaunchAgent（`dev.codex.pathkeep.backup` 或 `dev.codex.browser-history-backup.backup`），status 必須顯示 typed `legacy-launch-agent` issue 並把 UI 映射到 `INSTALLED_WARN`，讓使用者選擇一鍵修復或手動修復；不得把它顯示成 canonical installed，也不得因 canonical `com.yi-ting.pathkeep.backup` 缺失而直接顯示普通 `NOT_INSTALLED`。
- 2026-04-29 live repair follow-up：macOS canonical `com.yi-ting.pathkeep.backup` 如果仍 loaded 但 plist 已缺失，status 必須顯示 typed `macos-plist-missing-loaded` error 並映射到 `INSTALLED_ERROR`，提供 reinstall / remove / diagnostics，不得把 loaded-but-uneditable scheduler 當成普通未安裝。macOS remove / repair 必須用 `launchctl bootout gui/$UID/<label>` service target，才能移除沒有 plist 檔但仍留在 launchd 內的 canonical 或 known legacy jobs。

### 開機啟動與選單列圖示（2026-10）

Settings → General 的兩個開關。

- **開機時啟動**：登入時啟動 PathKeep。是否已註冊只看 OS（登入項目），PathKeep 的 config 不另存一份。
  - macOS：PathKeep 自己寫 `~/Library/LaunchAgents/com.yi-ting.pathkeep.login.plist`，內容是 `/usr/bin/open -g -a PathKeep.app --args --launched-at-login`。不用 `tauri-plugin-autostart` 的 LaunchAgent，因為它讓 launchd 直接執行 app 內的 GUI binary，macOS 26 會以 Launch Constraint Violation 殺掉（排程備份之前修過同一個問題）。不呼叫 `launchctl`，下次登入才生效。App 搬家後，下次啟動會把 plist 改指到新位置。
  - Windows / Linux：`tauri-plugin-autostart`（登錄檔 `Run` 值 / XDG autostart `.desktop`），同樣帶 `--launched-at-login`。
- **選單列圖示**：macOS 選單列 / Windows、Linux 系統匣。偏好存在 `AppConfig.menuBarIcon`（預設關），下次啟動照設定還原。選單：備份狀態（不可點）、立即備份、搜尋歷史…、打開 PathKeep、分隔線、結束 PathKeep。文字跟隨 `preferredLanguage`；「跟隨系統」時讀 OS 語言（與前端 `detectSystemLanguage` 同規則）。
  - 狀態行：備份中… / N 分鐘前已備份 / 備份未完成 / 備份失敗 / 還沒有備份過 / 尚未設定 / 暫時無法讀取備份狀態。來源是 app 內的備份（視窗或選單觸發，走同一條路徑）、啟動時讀 archive 的 runs（到 archive 打開為止），以及 owner 每次完成排程檢查時讀取的排程備份 ledger（每 5 分鐘也會再核對）。後兩者都取最後一次成功和最新一次沒存完整的備份，所以重開之後、或排程備份之後，「未完成」「失敗」跟視窗裡剛備份完一樣會顯示；同一類型後來手動或排程備份成功，就會清除先前的排程警告。已關閉的類型不計入選單列狀態。相對時間每分鐘重畫，不做 I/O。
  - 「搜尋歷史…」打開視窗並送出 `pathkeep://open-command-palette`，由前端打開 ⌘K。
  - 視窗、選單列與排程的備份結束都送出 `pathkeep://backup-finished`（`{ source: "app" | "menu-bar" | "schedule", report?, error? }`）。選單列手動備份後視窗會顯示結果；排程檢查後靜默更新備份狀態與歷史紀錄，包含檢查時還沒到期的情況。
  - Linux 需要 libappindicator 與面板上的 StatusNotifier host（GNOME 預設沒有）；缺任一個時 `menuBarIconSupported` 為 false。
- **登入啟動時的行為**：登入啟動永遠不把視窗推到用戶面前。選單列圖示開著 → 不開視窗，只在選單列出現（設定文案「登入時在選單列運行」）。圖示關著：macOS 同樣不開視窗，Dock 圖示還在，點它就叫出視窗；Windows / Linux 以最小化開在工作列，因為沒有 Dock，隱藏又沒圖示等於用戶找不到 app。
- **關閉視窗**：圖示開著 → 視窗隱藏，app 留在選單列（「結束 PathKeep」或 ⌘Q 才結束）。圖示關著 → 關視窗就結束 app，與之前一致。關掉圖示時若視窗是隱藏的，會把視窗叫回來。macOS 點 Dock 圖示會叫回隱藏的視窗。
- **結束時還有工作在跑**：手動瀏覽紀錄備份、使用者啟動的 Agent 對話備份（第一次備份、立即備份、重試或從選單列備份）、匯出、匯入或存檔維護在跑時，關視窗（圖示關著）、⌘Q 或「結束 PathKeep」都先說正在做什麼，問要等它做完、現在結束還是不結束；排程備份和背景佇列照常結束。macOS 的 Dock「結束」、登出與關機攔不到，照舊立刻結束。畫面見 [screens-and-nav.md](../design/screens-and-nav.md)「結束時還有工作在跑」，機制見 [desktop-command-surface.md](../architecture/desktop-command-surface.md)。
  - 升級 app 後第一次打開存檔時跑的存檔更新（schema 更新）也在這份清單裡，寫「正在為這個版本更新存檔」：選現在結束，更新停在中途，下次啟動從停下的地方接著做。開檔時真的要改一個已有的資料庫才算在更新，新建的存檔、已經是最新的存檔都不算（`vault-store` 的 `MigrationRegistry::on_update`，資料回填另有一個不改資料的「還有沒有要做」判斷）；從改第一個資料庫之前，算到這次開檔結束，成功或失敗都一樣。E2E `schema-update-quit.spec.ts` 在真的 v1 存檔上，更新途中關視窗、⌘Q，三種回答都試過。存檔不會因中途結束而壞掉：每個版本的結構變更和它的版本標記在同一個交易裡提交；要改資料的版本（Archive 第 15 版、Intelligence 第 2 版）每批 50,000 列一個交易，進度和那批資料一起提交。`store_schema/tests/killed_upgrade.rs` 在更新中途 kill -9 五次：交易寫到一半（其中一次有大量未提交的資料已寫進磁碟上的 WAL）、一批剛提交、版本設定做到一半。每次重開都從停下的那一批接著做，最後的內容與沒被打斷的更新逐列相同，完整性檢查通過；未加密與加密的存檔都測，macOS 與 Linux 都跑過（CI 在 Linux 上每次跑）。大存檔上最常被關的時刻是一條長語句跑到一半（例如建涵蓋全部造訪的索引），這沒有可以停住的點：手動跑的 `killed_at_moments_nobody_chose` 在 100 萬筆造訪的存檔上隨機時間點 kill 40 次，大多落在建索引途中，全部重開後同樣逐列相同。Windows 沒有跑過。
- 已知缺口：Windows / Linux 沒有 single-instance，app 隱藏在系統匣時再從開始選單啟動會開第二個 process。

### 平台注意事項

- **macOS**：`LaunchAgent` + `StartInterval` 使用秒級整數，可以承載分鐘級自訂間隔。
- **Windows**：`Task Scheduler` + `StartWhenAvailable=true`，XML repetition interval 使用 ISO 8601 duration（例如 `PT90M` 或 `PT1H30M`），能承載分鐘級自訂間隔並補跑錯過的任務。PathKeep 寫入給 `schtasks /Create /XML` 的 Task Scheduler XML 不包含 XML declaration，避免 Windows import path 因 encoding declaration 報 `unable to switch the encoding`；`LogonTrigger` 與 `Principal` 都綁定目前 Windows 使用者，避免非管理員安裝時變成 all-users logon trigger。Status verification 不做整段 XML 相等比對，因為 `schtasks /Query /XML` 會重排節點、補上 battery / idle / unified scheduling defaults，並可能把 principal user canonicalize 成 SID；PathKeep 只比對 command、arguments、repetition interval、logon trigger、interactive token、least privilege 與 `StartWhenAvailable` 這些行為欄位。
- **Linux**：使用 `OnCalendar=` 搭配 `Persistent=true`，因為 persistent 補跑只對 calendar timer 有效。不能直接表達的間隔改用較小步長：90 分鐘每 30 分鐘喚醒，7 分鐘每分鐘喚醒。plan 與 worker 共用這個實際步長；due 判斷只提前半個實際步長，因此 90 分鐘在第 90 分鐘執行，不會在第 60 分鐘執行，7 分鐘也要等到第 7 分鐘。

---

## 3. 數據導入

**作為**用戶，**我想要**從 Google Takeout 導入歷史數據，**以便**能把 Google 帳號端保留的更早的歷史紀錄也納入 archive。

### Google Takeout 導入

- GUI wizard 流程：
  1. 拖入 Takeout 的 zip、解壓後的資料夾（名稱裡要有 takeout，其他資料夾當成瀏覽器設定檔），或單一 dedicated Chrome history JSON 檔。用「選擇檔案」只能選 .zip。
  2. 先做 dry-run：掃描文件、識別格式、產生報告。
  3. **匯入兩種 Chrome 紀錄**：dedicated Chrome history payload（例如 `BrowserHistory.json`、`History.json`、德文化的 `Verlauf.json`），以及 2026-10-09 起「我的活動 → Chrome」的 JSON（依內容辨識，各語言的資料夾名都行；做法見 `docs/architecture/takeout-my-activity-tradeoff.md`），兩者各進自己的來源（`takeout::browser-history`、`takeout::my-activity`）。Takeout 不寫 JSON Lines，`.jsonl` 檔就算每行看起來像瀏覽記錄也不匯入（看起來像歷史的標 `needs-review`）；PathKeep 自己的 JSONL 匯出也不是匯入格式。
  4. dedicated Chrome history payload 的 parser 也必須對齊真實 Takeout envelope，而不是只靠 repo 自造 fixture；目前已驗到的 canonical shape 是頂層 `Browser History` 陣列，時間欄位使用 `time_usec`。
  5. wizard 的第一屏就必須明講「PathKeep 現在要什麼 Takeout 類型」，並教使用者在 Google Takeout 完成匯出後，先確認 zip / 資料夾 / 單一 JSON 檔裡是否真的有 dedicated Chrome history payload，再進入掃描。
  6. 若使用者提供的是「我的活動」的 `.html` 匯出（Takeout 的預設格式），UI 不能只顯示 generic ignored / no matches；必須直接說 PathKeep 讀不了 HTML，請在 Takeout 把「我的活動」改為 JSON，或改勾 Chrome。
  7. 獨立的 Typed Url、Session、Takeout 索引和其他產品檔案列為 `known-but-ignored`。只有會匯入的歷史檔計入進度並建立來源。Chrome 歷史檔同時含有 Typed Url 或 Session 時，仍匯入其中的歷史陣列。
  8. 看起來像瀏覽歷史、但其實屬於更寬的 Google activity surface（搜尋、地圖等其他產品的「我的活動」）不匯入；「我的活動 → Chrome」的 JSON 只取 `products` 含 Chrome、有網址的紀錄（「Used Chrome」不是造訪）。
  9. 真正未支援或 parse 失敗的 payload 才進入 review / quarantine follow-through，並在 UI 中顯示原因和檔案摘要。
  10. 用戶確認後，才正式寫入 archive。
- path recognition 不能再只靠檔名 substring；已知 English / German 檔名可以走 fast path，但對 direct JSON 與未知語言檔名也必須靠 payload header sniff 辨識 dedicated Chrome history shape，而不是繼續擴張 hardcoded locale tables。
- 導入前的預覽：用戶能看到將導入多少筆記錄、時間範圍、會不會與現有記錄重複。
- dry-run / preview 必須回報 candidate item 數量、preview entries、preview time range、detected locale、以及依 `will-import / known-but-ignored / needs-review / parse-error` 分組的 file report。batch review 仍要保留可回看的 audit artifact 路徑。
- import / onboarding finalization / manual backup 的 progress surface 必須持續回報 typed phase、current/total、percent、detail、目前 source/profile label、record-level processed/imported/duplicate/skipped counters，以及 structured `logEvents`（level / code / source label / counters / diagnostic）。legacy `logLines` 只作 fallback，產品 UI 不應把 raw backend prose 當成主要 copy；若單一大型檔案或 SQLite profile 在 active write 階段沒有可信 percent，UI 必須改成 indeterminate progress 並持續顯示遞增的 record counter，而不是長時間停在假 `0 / 1 · 0%`、假 `1 / 2 · 50%`、或只顯示 `1 / 1` 檔案 / profile 進度。post-import 的 backup / rebuild / shell refresh 只能作為 background-style follow-up，不能讓前景 overlay 因等待整串收尾而卡死；導入主路徑也不得同步重建整個 derived search projection，只能刷新本次 import batch 影響到的 bounded URL-document 集合。
- import / manual backup 這類 archive-write 任務必須下沉到 shell-owned task store：Import route 只負責啟動與顯示 handoff card，Jobs 是 canonical live progress / console / recovery surface，sidebar footer 顯示 compact status；使用者切頁後不得丟失進度。當已有 archive-write task 正在跑時，第二個 import / backup action 必須連到現有任務並通知使用者，而不是啟動並行寫入。
- 若 import batch 的 audit artifact 遺失或上一次 post-commit 寫入失敗，recent batch preview 與 doctor repair 都必須能重建同一批 JSON review artifact，而不是讓 committed batch 永久失去 review surface。
- 批次列表與批次內的記錄都有續讀游標；16 個批次、24 筆預覽只是預設頁大小，不能讓較舊批次或其餘記錄無法到達。未完成的撤銷 / 恢復與 interrupted 批次（app 關掉或當掉時停在中途的匯入）優先顯示；使用者按「停止」的是 stopped，照時間排，不排到前面。後端契約見 [data-model](../architecture/data-model.md#turso-archive-read-contract)。
- Takeout 預覽逐筆讀取壓縮檔或資料夾中的歷史，僅保留預覽列和統計。需審閱的檔案讀完且通過 ZIP 校驗後才出現在隔離目錄。
- Takeout 逐檔列出缺少可讀網址或時間的筆數，預覽、匯入與批次紀錄採用同一組數字。Google 以加密標記代替瀏覽紀錄時，會指出哪些檔案的瀏覽資料未匯出，筆數未知。缺少歷史陣列或 JSON 後有多餘內容會回報解析失敗；走訪無法讀取的子目錄時，回報其路徑。
- Takeout 的兩種 Chrome 紀錄都由新到舊排列（實際檢查的三份匯出都是），同一網頁同一微秒的幾筆因此一定相鄰，PathKeep 靠相鄰來替它們編號、分成不同的造訪。檔案若不是由新到舊，預覽與匯入都對那個檔案加一則備註（`takeout-out-of-order`）：同一網頁同一時刻、在檔案裡沒有相鄰的幾筆，可能被存成了一筆。順序本身不影響其他紀錄。
- 匯入卡的預覽、匯入完成的結果和「最近的匯入」的檢視，依 `skippedByReason` 每種原因寫一句整份匯入的筆數（「略過了匯入檔案中的 N 筆記錄，因為它們沒有網址／沒有時間」），取代每個檔案各一句；這之前的批次沒有這組數字，照舊顯示每個檔案的句子。Google 扣下的瀏覽紀錄（Chrome 同步用了密碼加密）只說一次：Google 因為同步加密沒有把 Chrome 瀏覽紀錄放進這份匯出、同步加密開著時 Takeout 拿不到、電腦上瀏覽器裡的紀錄不受影響；這時不再提示「去 Takeout 勾 Chrome」。
- Chrome 歷史和「我的活動」都保留微秒。同一頁在同一毫秒內開了兩次，兩次都會保存。再次匯出時，檔案開頭多了新紀錄也能對上先前的造訪。
- 中斷的匯入接著做（2026-10-11）：Takeout 匯入在使用者按「停止」、app 關掉或當掉時停在中途，已寫入的部分照常保留（狀態 stopped 或 interrupted）。同一份匯出（同一個路徑）再匯入一次，就接著寫進同一批，而不是另開一批：整份重新讀過，之前那次寫過的紀錄既不算新增、也不算「已經在存檔裡」，寫過的頁不再重寫搜尋文件，所以前段很快；結束時這一批的數字包括兩次寫入的，匯入卡寫「接著完成了 {日期} 中斷的這份匯出」。已經完成或已撤銷的匯入不會被重新打開：同一份檔案再匯入是新的一批，裡面的紀錄都是重複。瀏覽器檔案匯入（Browser Direct）每次仍是新的一批。
- 匯入中可以停止（2026-10-11）：Takeout 與瀏覽器檔案匯入的卡片在匯入中有「停止」，寫完手上這一批（最多 10,000 筆）就停。停下不算失敗：卡片寫「已停止。存下了 N 筆新的瀏覽記錄」，N 是這一批匯入實際存下的；Takeout 再匯入同一份就寫進同一批完成它（從頭再讀一遍，已存的很快略過：100 萬筆約 62 秒，進度從 0 數起），瀏覽器檔案再匯入則補上其餘的、已存下的算作已在存檔裡。存下的造訪照常進洞察。剛好寫完最後一批才按的，照常完成。匯入在整個 app 裡只有一份（`import-runner.tsx`），離開 Backup 再回來，進度與「停止」都還在。
- 導入後可回滾：用戶可以查看每次導入的記錄，如果發現導入的數據有問題（髒數據），可以回滾整次導入。
  - Takeout rollback 走和 backup / revert 相同的 soft-hide visibility model：imported rows 從正常 recall / export 中隱藏，但 raw facts、manifest 和 snapshot artifact 保持可審計。
  - 回滾後必須支援 un-revert / restore，讓整批 import 能恢復可見。
  - 撤銷與恢復跟匯入一樣改了算進洞察的造訪，所以一樣把洞察標成過期、排好重建（2026-10-13 起；之前撤銷後洞察照舊算著那些造訪，直到下一次備份或手動重建）。重建只排這次動到的設定檔：這一批自己的，加上因為它的造訪藏起或回來而換成另一份來算的同一次造訪所在的設定檔。中途停下再接著做時，這些設定檔記在那次 run 上，不會漏。
- Import review surface 應把 `new import wizard` 與「這次匯入結果」放在首要層級；recent batch history、revert / restore、doctor report 與 repair CTA 退到次要 review surface，避免歷史批次搶走新匯入流程的注意力。
- 提供詳細但可掃讀的操作指南：怎麼從 Google Takeout 請求 Chrome 匯出、怎麼下載，以及如何確認壓縮包 / 資料夾裡真的有 dedicated Chrome history JSON，而不是 My Activity JSON / HTML。
  - 2026-10-09 介面：匯入卡在拖放區下有可展開的「怎麼從 Google Takeout 取得」（打開 takeout.google.com 全部取消選取、勾 Chrome〔資料選項裡可以只留歷史記錄〕、以 .zip 建立匯出、拖進來不用解壓縮；並說明 Takeout 裡是 Chrome 同步到帳號的歷史，可能比本機 Chrome 久）。預覽時若匯出裡有 HTML 的「我的活動 → Chrome」，寫明 PathKeep 讀不了、請改為 JSON 或改勾 Chrome；什麼都沒找到時寫明檔案裡沒有 Chrome 歷史與該怎麼匯出。JSON 的「我的活動」照常預覽與匯入（Google 的轉址解開、標題去掉 `Visited `）。匯入的造訪若別的來源（瀏覽器本身、另一份匯出）已經有同一次（同網址、1 秒內），一併保存、只算一次，卡片多一行說幾筆是這樣（`docs/architecture/same-visit-across-sources.md`）。同一份匯出裡同時有 Chrome 歷史與「我的活動」時，先寫 Chrome 歷史，「我的活動」的副本記成已在 archive，跟檔案在 zip 裡的順序或資料夾名稱無關。`takeout-import.spec` 驗這幾種情況，包括一個照 Google 寄出的樣子做的 .zip（`Takeout/` 下有 Chrome 的 `History.json` 與其他檔案、「我的活動」的 JSON）。

### 瀏覽器直接導入

- 同樣走 Preview/Manual/Execute 流程。
- 2026-10 介面：Backup →「匯入瀏覽器歷史」卡，選檔案或資料夾（瀏覽器模式貼路徑），可選「來自」哪個瀏覽器（預設自動辨識；Edge / Atlas / Comet 會帶 `browserName` 保留產品名）。拖進視窗的檔案依名稱分給這張卡或 Takeout 卡（`History` / `History.db` / `places.sqlite` / `.sqlite` / `.db` 與其他資料夾 → 這張；`.zip` / `.json` / 名稱含 takeout → Takeout）。預覽顯示新增幾筆、存檔已有幾筆、檔案裡共幾筆、時間範圍與最近幾筆；按「匯入 N 筆」才寫入。
- `inspect_browser_history` 讀存檔（需要 session key，受 App Lock 限制），每筆照匯入的同一套身分規則（`archive/ingest/identity.rs` 的 `Preview::classify`：網址加瀏覽器原始時間，Firefox 再加造訪種類）分成三種：存檔已有（`duplicateItems`，預覽列 `status` 為 `duplicate`）、新增、以及 Firefox Sync 給回的副本（`sameVisitItems`，`status` 為 `same-visit`）：副本會一併保存在原本那筆後面、只算一次，不是新造訪，也還不在存檔裡。所以預覽的「新增」就是匯入會加的可見造訪數；只有副本的檔案仍有「匯入 N 筆」，卡片多一行說幾筆是同步副本，匯入完成的結果也列出來。存檔從沒見過這個 profile 時也照這套規則，檔案裡同一次造訪的幾列（Chrome redirect 的幾跳）算一次。沒有瀏覽器原始時間的舊資料仍照 `(source_profile_id, source_visit_id)` 或 `event_fingerprint` 比對。手選檔案的 profile id 由路徑雜湊得出，同一個檔案再匯入時才會比對到；換路徑視為另一個來源。`browser-import.spec` 驗一份被 Firefox Sync 重建、只剩副本的檔案。
- Backup 的瀏覽器檔案匯入（Browser Direct）必須走 `inspect_browser_history` / `import_browser_history`，不得把本地 `History` / `History.db` 送進 Google Takeout parser。
- Browser Direct 目前公開承諾只顯示已驗證的 Google Chrome、Microsoft Edge / Edge Dev、Firefox、macOS ChatGPT Atlas browser history profile、macOS Perplexity Comet browser history profile、與 macOS Safari baseline；其他 adapter 即使有內部 parser / discovery coverage，也不能在這個 UI 入口升級成公開承諾。
- Microsoft Edge / Edge Dev 必須被當成 Chromium-family adapter：`browserFamily` 使用 `chromium`，但 `profileId`、`source_profiles.browser_product` 與 UI 顯示必須保留 `Microsoft Edge` / `Microsoft Edge Dev`。只有手動選 raw `History` 且沒有 discovery metadata 時，才可使用 generic Chromium fallback。
- Safari Browser Direct 接受直接選取 `History.db`：每次造訪的時間是 2001 年起的秒數，換成本機的日；頁面的名稱取 Safari 為它存的最新一個標題（最後一次造訪沒有標題就往前找）。Safari 不記哪一頁開啟哪一頁，洞察照實說不知道。`browser-import.spec` 驗另一台 Mac 的 `History.db`：預覽、匯入、每天的造訪數、名稱、重看不重複。
- Firefox Browser Direct 必須接受 profile directory 或直接選取 `places.sqlite`，`browserFamily` 使用 `firefox`，source kind / file metadata 使用 `firefox-history` / `firefox-places-db` / `Firefox`；導入只承諾 history baseline，不補造 Favicons、downloads 或 keyword-search sidecars。
- ChatGPT Atlas 必須被當成 Chromium-family adapter：`browserFamily` 使用 `chromium`，profile identity 使用 `atlas:<raw-profile-dir>`，parser / source-evidence / import-batch rollback flow 全部重用 Chromium Browser Direct 路徑，但 `source_profiles.browser_product` 與 UI 顯示必須保留 `ChatGPT Atlas`。
- ChatGPT Atlas Browser Direct 導入範圍只包含 `<profile>/History` 與 Chromium sidecars such as `<profile>/Favicons`；不讀 Atlas workspace、chat、tab、bookmark、suggestion 或其他 app-state 資料。
- Perplexity Comet 必須被當成 Chromium-family adapter：`browserFamily` 使用 `chromium`，profile identity 使用 `comet:<raw-profile-dir>`，parser / source-evidence / import-batch rollback flow 全部重用 Chromium Browser Direct 路徑，但 `source_profiles.browser_product` 與 UI 顯示必須保留 `Perplexity Comet`。
- Perplexity Comet Browser Direct 導入範圍只包含 `<profile>/History` 與 Chromium sidecars such as `<profile>/Favicons`；不讀 Comet AI memory、Perplexity account / workspace data、chat、tab、bookmark、suggestion 或其他 app-state 資料。
- Safari local `History.db` 導入必須包含 staging snapshot、`PRAGMA quick_check`、schema detection、preview rows、canonical URL / visit 寫入、import batch、source evidence / capability snapshot、bounded search projection refresh、re-import dedupe，以及 import batch revert / restore；source evidence 必須隨 parser batch 流式交給 spool builder，不得把三個月或更大的 typed/native evidence 全部留在 parser return payload。
- Safari 只承諾 `History.db` 能提供的 history baseline 與 source-native evidence。不得偽造 Chrome 才有的 Favicons sidecar、downloads、或 keyword-search sidecar。
- Safari 缺少 Full Disk Access 時，detected profile 必須保留在 Import / Onboarding UI 中並顯示 needs-access guidance，且提供打開授權步驟的 action；discovery payload 要區分 `historyExists` 與 `historyReadable`，不能把「檔案存在」誤當成「可備份」。手動選取不可讀 `History.db` 時，錯誤訊息也必須指出 Full Disk Access 並提供同一個設定 action，而不是 generic parse failure；manual backup / onboarding backup 若只有 Safari staging 失敗，必須讓其他可讀 profile 成功 commit，並以本地化 warning/notice 說明 Safari 本次被略過，不能把 raw backend error 直接顯示在中文 UI。
- Step-by-step UI：
  - 每個步驟都說明我們在做什麼、為什麼要做這件事。
  - 自動化模式下：逐步展示進度，且 phase/log/progress 需要在整個執行期間持續更新。
  - 手動模式下：每步有操作指南，能複製命令，做完再進下一步。

### 模塊化設計：獨立 Rust crate

瀏覽器歷史紀錄的解析和導入邏輯應設計為**可獨立發布的 Rust crate**（例如 `browser-history-parser`），而不是深度耦合在 vault-core 中。

- **解析層**：各瀏覽器的 History DB parser（Chromium、Firefox、Safari、Google Takeout）封裝為獨立 crate，提供結構化的歷史紀錄數據，不依賴 archive schema 或 Tauri。
- **公開 API**：對外暴露 schema detection、history/visit/URL parsing，以及對「已提供的 profile / DB 路徑」做 metadata inspection 的能力。
- **平台邊界**：OS 級的已安裝 browser / profile discovery、權限檢查、staging copy 仍留在 `vault-platform` / `vault-core`，不塞進 parser crate。
- **對社區的價值**：瀏覽器歷史紀錄的解析是一個通用需求（其他備份工具、分析工具、研究項目都可能用到），把這部分獨立出來可以讓其他開發者直接使用。
- **vault-core 作為消費者**：vault-core 依賴這個 crate，在其之上實現 archive 寫入、去重、run 管理等業務邏輯。
- **版本獨立**：parser crate 可以獨立發版，追蹤瀏覽器更新更靈活。

---

## 4. 數據匯出

**作為**用戶，**我想要**把 archive 數據匯出成通用格式，**以便**能在其他工具中使用或做長期備份。

### 本地匯出

- 支援格式：HTML、Markdown、純文本、JSONL。
- 匯出支援篩選：profile、時間範圍、domain、搜尋 query。
- 匯出只包含**當前可見** query 結果；已回滾或 hidden 的 facts 不會進入 artifact。
- 匯出報告記入審計日誌。
- 匯出前先跳系統的儲存對話框（2026-10-13）：建議檔名「PathKeep history 日期.副檔名」、預設在「下載」，存在使用者選的地方；關掉對話框就什麼都不做。以前一律寫進 app 自己的 `exports` 資料夾（應用程式資料裡，平常沒人看，「刪除所有資料」會一起刪），那裡現在只剩舊檔，「釋放空間」照舊能清。
- 匯出時 Settings 顯示進度條、已寫筆數 / 約總數 / 檔案大小與剩餘時間，可以停止。停止的匯出不留下任何檔案（連暫存檔都刪掉）；離開 Settings 再回來，進度還在。總數用 archive 快取的可見筆數，所以寫「約」。

- Turso 一般歷史匯出逐頁讀取，不把整份結果留在記憶體；開始時固定最高 visit ID，忽略畫面當前頁與游標。每頁讀已提交的狀態，新增 ID 留給下一次匯出。加密 archive 同樣可匯出四種既有格式。

### 整機資料遷移（Export / Import）

PathKeep 是 local-first，**不再提供雲端備份/上傳**。如果使用者要把整個 archive 從一台機器搬到另一台，走 Settings → Storage →「搬到另一台電腦」的 bundle 流程（後端稱 `.pathkeep-bundle`，介面預設檔名是 `pathkeep-<日期>.pathkeep`）：

- **Export**：將 archive、source evidence 與 agent 資料庫完整複製，用獨立的匯出密碼加密後打包。每張表的列數與內容摘要須一致；ZIP manifest 記錄每個檔案的 SHA-256 與大小。
- **Import → Preview → Apply**：先驗證 manifest；Apply 使用 `options.sourceArchiveKey` 提供匯出密碼，在 staging 驗證檔案與資料庫、重建搜尋後才換檔。覆蓋既有 archive 需要 `confirmOverwrite=true`，也可以匯入空白 project root。目的機保留自己的 App Lock 設定與秘密；空白目的機先不啟用 App Lock，避免要求未搬移的來源 passcode。「在鑰匙圈記住密碼」也是目的機自己的選擇（2026-10-07）：開著的話，匯入後鑰匙圈換成搬來的 archive 的金鑰；關著或空白目的機就不存。v0.3 的 bundle 匯入照同一條規則。匯入後的 archive 一律加密，匯出密碼就是它在目的機上的 archive 密碼（之後可在 Security 更改或關閉加密）；介面在匯出時就這樣說明，並要求輸入兩次。長時間的匯出、匯入、加密切換與還原在對話框中顯示 `get_maintenance_progress` 的進度與「停止」。
- 安全副本不搬（用戶 2026-11-15）：它們是做出它們的那台電腦的回復點，各是整份存檔大小，換一台電腦用不上。匯出時跳過，對話框寫「App 密碼、備份排程和安全副本會留在這台電腦上」。匯入時這台電腦的安全副本留在原地、照樣列在還原清單上，「匯入之前」那一份裡不再包著它們；瀏覽器歷史檔的複本換成檔案裡的。v0.5 以前做的搬家檔帶著原來那台電腦的副本，匯入時加進這台的清單：這台已有一模一樣的就不再加，同名但內容不同就換個名字加（`name-2`；新名字底下不能有那個資料庫的任何檔案，留在那裡的記錄檔會被讀進來）；上次匯入同一個檔案時換過名字的那份也算這台已有的，同一個檔案匯入兩次不會加兩份；舊格式的副本比的是資料庫本身：資料庫檔和它的 `-wal`、`-journal`（空的等於沒有），不比 `-shm`（SQLite 重建的索引，每次打開都會寫）。`raw-snapshots/` 裡有讀不到的資料夾時，匯出和匯入都停下，不把它當成沒有副本的資料夾。只有名字撞上的副本才讀內容來比。檢查檔案時就說這件事。`upgrade-v05.spec` 用 v0.5.0 自己做的搬家檔驗。
- 搬家匯入保留本機的 Agent 對話，加入檔案裡的對話。同一段對話共用一個對話身分，本機的標記優先。專案的命名、資料夾歸屬、建議的答覆、分區與釘選也合併：同一個資料夾就是同一個專案，本機做過的選擇優先，只有檔案裡有的整個帶過來，排在本機的後面；匯入之後專案頁的「復原」不會把匯入退掉。匯入紀錄的新增數量與可撤回數量只計主對話。撤回時，子代理對話隨主對話一起保留副本並移到垃圾桶。匯錯可以從匯入紀錄撤回，也可以在還原「匯入之前」時一併撤回。撤回先保留安全副本，再把該次新增的對話移到垃圾桶；在本機又有新內容的對話繼續保留。
- 搬家匯入也保留本機的 Ask 對話，加入檔案裡的（Claude 2026-11-27 定，跟還原時 Ask 對話留在本機同一個道理：不然本機的 Ask 對話只剩在「匯入之前」那份副本裡，而還原那份副本又不動 Ask 對話，等於拿不回來）。兩邊都有同一段時，用本機的整段（訊息、執行紀錄、引用）。本機那份讀不了時用檔案的。撤回匯入只處理 Agent 對話，匯錯的檔案帶來的 Ask 對話要在 Ask 裡刪（`WORK-ASK-IMPORT-UNDO`）；匯入對話框照這樣寫。
- 若重新解析後同一段對話換了 ID，撤回資格會跟著對話走。先前用過這個 ID 的其他匯入仍列在紀錄裡，但不能再撤回這段對話。撤回只會清除能確認是該次匯入帶來、後來也沒在本機改過的標記。
- 搬家檔帶走使用者改過的網站分類、搜尋引擎規則、網頁正文與它對應的網址。從 v0.5 或更早的搬家檔匯入時，預覽顯示版本範圍。目的地在存檔內時使用 `exports/pathkeep/format-3/`。
- Agent 對話、audit、原始來源快照與保留的 sidecars 會搬到目的地；附件與設定同樣用匯出密碼加密，匯入後修正附件路徑，來源 checkpoint 可繼續重播。抓取保存的網頁正文（`sidecars/intelligence-blobs/`）也一起搬：它是用戶資料，網頁再抓一次可能已改變或消失（用戶 2026-10-07：用戶資料一律跟著備份和遷移）。`derived/`、平台排程、App Lock secret 與模型不進 bundle；目的地的搜尋索引從 archive 重建。
- **較新版本做的檔案**（2026-11-15）：檔案的格式比這一版寫的最新格式還新，或它的存檔資料庫結構比這一版的新，檢查檔案時就拒絕（`move-file-too-new`），還沒問密碼；格式相同、但檔案裡設定檔的版本宣告這一版讀不了或改不了，匯入在動任何東西之前拒絕（`archive-reader-too-old` 等）。兩種在對話框裡都說「這個檔案是較新版本的 PathKeep 做的，先到「設定 → 關於」更新再開」，存檔不變。`move.spec` 拿真的匯出檔改成下一個格式驗前者。
- 匯入透過既有 interruption journal 恢復。中斷後的回滾只放回內容和當初一模一樣的原檔、只拿走當初暫存進去的那份；拷貝到一半的副本（原檔變短或少一個）會停下、什麼都不動。匯入到新資料夾在設定檔落地前中斷，下一次啟動照紀錄退回成空資料夾，不會被當成「設定檔不見的存檔」打不開。exFAT / FAT32 上改名到一半斷電可能讓一個檔案同時掛在兩個名字下，回滾不刪其中一個，而是把另一個名字移進 `quarantine/`（算進磁碟用量，可在「釋放空間」刪掉，建議先檢查磁碟）。設定檔是安裝第一個放上、回滾最後拿走的，任何一步中斷，新存檔的檔案旁邊都有它的設定檔（0.5 會打開沒有設定檔或沒有版本宣告的資料夾，以前兩步之間會讀到新舊混在一起的存檔）。發布之後中斷，下一次啟動在刪暫存與備份之前先核對每個檔案：新檔在原位且內容對，或還在暫存而原位空著（搬進去）；被安裝拿掉的檔案不在原位，或是原本的內容（搬回備份）；其他情況停下、紀錄全留。這是為了「發布前後各拷一半」的資料夾副本：以前會把唯一一份新資料庫跟著暫存刪掉。`config.json` 是符號連結時安裝直接拒絕，什麼都不動。被取代的存檔變成一份「匯入之前」的安全副本（`quarantine/v06/previous-generations/before-import-*`）：列在「從安全副本還原」的清單裡、算進磁碟用量、在「釋放空間」可以單獨勾選刪掉，不會自己被刪（用戶 2026-11-15）。從安全副本還原時被取代的存檔同樣變成一份「還原之前」的副本。還原只帶回瀏覽紀錄：存檔的加密方式、密碼、App Lock 與「鑰匙圈記住金鑰」維持現在的樣子，副本的資料在還原時改用存檔的金鑰；Agent 對話不動（用戶 2026-11-15）。可用 `get_maintenance_progress` 取得進度，`cancel_maintenance` 取消尚未發布的操作。

### 刪除所有資料（Delete all data）

Settings → Storage 的「刪除所有資料」走 PME：`preview_wipe_all_data` 列出每個會刪的路徑與大小、總位元組、archive 可見 visit 數（取最近一次成功 backup 快取的總數，不跑 `COUNT(*)`）、系統 keychain 裡是否存有 archive key，以及是否裝了自動備份（`removesSchedule`，`scheduleItems` 是排程器自己回報的已安裝項目：macOS 的 LaunchAgent plist 路徑、Windows 的 `Task Scheduler:<label>`）；`wipe_all_data` 只接受字面上的 `"DELETE"`，否則拒絕且什麼都不刪，成功時回傳 `WipeReport { scheduleRemoved, scheduleError }`。App Lock 鎖定時兩者都拒絕。

- **會刪**：`archive/` 內所有檔案（archive / source-evidence DB 與 WAL/SHM、import 留下的 `*.bak-*`、rekey/restore/import marker），`derived/`（search、intelligence、AI 向量、agent 對話）、`sidecars/`、`raw-snapshots/`、`staging/`、`quarantine/`、`audit/`、`exports/`、`models/`（下載的 embedding 模型）、`integrations/`、`schedule/`（排程執行的 log 與嘗試紀錄），先前的刪除留下的 `wipe-trash-*`，app root 的 `*.bak-*`、App Lock 狀態與 passcode 檔、0.5 以前的版本留下的 Stronghold 檔（`vault.hold`、`stronghold-salt.txt`；Stronghold plugin 註冊了卻從沒用過，2026-10 移除）、`config.json`；keychain 的 archive key 與每個 AI provider API key；**已安裝的自動備份**（用戶 2026-10-02 決定：留著它只會每次執行都失敗在 "archive has not been initialized"）。排程狀態為 installed / mismatch / permission-warning 時才移除；Linux 只有手動設定、舊 label 的安裝（`legacy-install-detected`）走 Backup 的修復，都不碰。
- **保留**：`logs/`、`diagnostics/`（刪除失敗時唯一的紀錄；不含 visit 資料）、移除排程時排程器自己寫的 `audit/scheduler/remove-<時間>.json`（只記 task 名稱與移除的檔案）、`archive/.pk-archive-write.lock` 與 `archive/.pk-owner.lock`（擁有權鎖的 inode，刪掉會讓兩個程序各鎖一個檔）。使用者的瀏覽器 profile 永遠不碰：所有目標都是 app root 底下的固定路徑。
- **順序**：查排程狀態並產生移除用的 plan（此時 config 還在）→ 取得 in-process gate、跨程序 write lock 與設定檔的 gate → 先處理上一次沒做完的刪除（見「失敗與中斷」；不先處理，新的紀錄會蓋掉還沒清的 key）→ 在資料夾裡建 `wipe-trash-*` 資料夾，寫 `.pk-wipe-v2.json` 紀錄（使用者確認時的 `config.json` 原文、要寫入的空設定檔、trash 的名字、要清的 provider id 與排程 plan）→ 把 `config.json` 換成空的、未初始化的（帶版本宣告：存檔原本的，沒有就用本版的；所有背景 worker 迴圈在下一次檢查時停，0.5 也不會把刪到一半的資料夾當成第一次啟動）→ 讓這之前啟動的所有背景 worker 與 job 停下（process 內的停止世代：等下一次重試的 worker 不再睡、執行中的 job 在下一個檢查點停，不必讀它在資料庫裡的那一列）、也要求執行中的 AI / intelligence job 停止、取消 chat 與模型下載、等背景 worker 結束（最多 30 秒）→ 把每個要刪的東西記進紀錄（同一個資料庫的主檔排在它的 `-wal`／`-shm` 前面；看不了的項目，例如沒有權限、磁碟錯誤，直接停下，不當成不存在；名稱寫不進紀錄的，見「失敗與中斷」）→ 照這個順序每個各用一次改名搬進 trash → 用「沒有設定檔時怎麼判定」的同一條規則獨立掃一遍，trash 以外還有存檔資料就不往下走 → 紀錄改成「全部搬好了」（commit）→ 刪 trash → 清 keychain → 走排程器既有的 remove 路徑移除自動備份 → 刪紀錄 → 刪 `config.json`。原本就沒有設定檔時，空設定檔在寫紀錄之前先寫好，在有日誌的檔案系統上紀錄不會單獨留在沒有設定檔的資料夾。exFAT／FAT32 上在資料夾裡寫東西時斷電，設定檔可能不見：紀錄旁邊有它記的 trash（寫紀錄之前以隨機名稱建立，證明紀錄屬於這個資料夾）時，判為中斷的刪除，照下面的規則搬回或做完；沒有 trash 的紀錄是從別處帶來的，資料夾照「設定檔不見的存檔」處理。執行後 `app_snapshot` 回報 not initialized，前端導回 onboarding；desktop session key 一併清除。
- **排程移除失敗**：排在檔案之後，失敗時資料已經刪完。不讓整個刪除失敗：app 仍是 not initialized，紀錄照樣刪（留著會讓每次啟動與每次 onboarding 重跑刪除，OS 不讓移除的 task 會永遠擋住設定），`WipeReport.scheduleError` 帶原因；對話框先顯示「資料已刪除，但自動備份沒能移除…設定完成後到「備份」關閉」，按「繼續」才回 onboarding。
- **失敗與中斷**：commit 之前什麼都沒刪。途中失敗（worker 停不下來、某個檔案搬不動），同一次呼叫就把東西全部搬回原位、放回原本的 `config.json`，對話框照實說「沒有刪除任何內容」，存檔關著，像鎖定後一樣重新打開；當機或斷電則由下一次啟動照紀錄搬回。commit 之後只會往前走：下一次啟動把它做完（包含紀錄裡的 provider key 與排程）。做完時只刪自己的 trash，不刪目標位置上現在的東西：commit 只證明使用者確認刪除的是 trash 裡的東西，而中斷到下一次啟動之間資料夾可能離線過，那裡的東西可能是使用者自己放回來的（例如從備份還原）；trash 以外看起來是存檔的東西記進日誌、原地不動，資料夾之後讀成設定檔不見的存檔（2026-11-15 第三輪審查改的，之前在設定檔是空的那份時會就地刪掉）；電腦上根本沒有鑰匙圈時（例如沒有 Secret Service 的 Linux 桌面），裡面就沒有 PathKeep 的 key 要清，這一步算做完；鑰匙圈在、但拒絕刪除才是失敗。之前沒有鑰匙圈也算失敗，刪除停在這一步，之後每次啟動都重試同一步，永遠回不到能重新設定的狀態（2026-11-29 在 Kubuntu 22.04 驗收時遇到）。開啟加密時不存鑰匙圈的那一步也是同一個道理，不再跳出「鑰匙圈沒能更新」。同一次呼叫裡失敗（例如鑰匙圈出錯）回報 `archive-wipe-unfinished`，對話框說「刪除沒有做完，重新設定之前會先做完」，按「繼續」回 onboarding。寫 commit 本身回錯時（改名之後的 flush 失敗，紀錄可能已經落地）不在同一次呼叫裡搬回，否則下一次啟動讀到「全部搬好了」會把搬回去的刪掉；回報 `archive-wipe-stopped`，對話框說「刪除中途停止了，下次啟動會把刪除做完，或把所有內容放回原處」，由下一次啟動照磁碟上的紀錄決定。啟動時（Tauri setup）、`initialize_archive`、匯入、還原與轉換開頭都會先處理沒做完的刪除，onboarding 不可能重新打開半刪的 archive。紀錄只在資料夾裡的設定檔是它記下的兩份之一，或沒有設定檔而它記的 trash 在這裡時才動作；資料夾裡是別份設定檔時（從備份還原、匯入過、紀錄被帶到別的資料夾）就把整份紀錄改名搬進 `quarantine/`（它是使用者確認刪除的那份設定檔唯一的副本），其他東西都不碰，trash 也不碰（之前會刪紀錄、把設定檔寫進 trash，可能蓋掉 trash 裡同名的東西）；沒有設定檔、也沒有它記的 trash 時，沒有東西證明紀錄屬於這裡，資料夾照「設定檔不見的存檔」拒絕打開，紀錄原地不動。搬回時以使用者確認刪除的那份存檔為準、整份放回，順序和搬進去相反：同一個資料庫的 `-wal`／`-shm` 先回來、主檔最後，所以任何一步中斷，原位的主檔旁邊都是它自己的 `-wal`／`-shm`；主檔在原位、它的 `-wal` 卻還在 trash 裡，不是任何一步中斷會造成的（是之後有人放進來的），停下、什麼都不搬。原位現在的東西，和 wipe 沒記下的位置上出現的東西，都搬進 trash 的 `displaced/`，不刪，也不留在存檔裡（資料庫旁邊留著別份的 `-wal`/`-shm`，SQLite 會把它一起讀進去）。記下的項目兩邊都找不到時（例如中途拷貝的副本少了一部分）就停下，什麼都不搬，紀錄保留：trash 空了不代表全部都放回去了。還有檔案、或有 `displaced/` 資料夾（即使是空的：exFAT 上掛在兩個名字下的空資料夾有自己的空間）的 trash 會留著，下一次「刪除所有資料」會列出並刪掉。exFAT / FAT32 上改名到一半斷電，一個檔案可能同時掛在兩個名字下；搬回時什麼都不刪，所以兩個名字都留著。資料夾的副本（例如中途拷貝出去的）對紀錄來說就是同一個資料夾：commit 前搬回，副本拿回自己的存檔；commit 後做完，刪掉的是使用者確認刪除的那份資料的副本。紀錄裡的路徑一律是相對於資料夾、以 `/` 連接的名稱，任何系統讀起來都一樣（外接磁碟上的資料夾會在 Windows、macOS、Linux 之間搬）；名稱裡有 `/`、`\`、`:`、NUL 的解不出來，什麼都不動。`archive/` 裡有這種名稱的檔案時，刪除在寫紀錄之前就停下，錯誤訊息會說出檔名。PathKeep 0.5 留下的 `.pk-wipe-in-progress.json` 只在沒有設定檔時照 0.5 的方式就地刪完。刪除在最後一步之前中斷，資料夾裡只剩空的、帶版本宣告的設定檔時，重新設定寫的第一份設定檔不帶那個版本宣告（它說的存檔已經不在），新存檔在 stores 建好後才蓋上。
- **測試與開發**：debug build 設了 `PATHKEEP_PLATFORM_TEST_SANDBOX_DIR` 時排程讀寫沙盒檔案；Rust 測試與 E2E 都在沙盒裡裝一個排程再刪除，確認不留下任何 task。沒設沙盒的 debug build（例如直接 `tauri dev`）跟正式版一樣操作真的排程器；但 debug build 若用 `CHB_PROJECT_ROOT` 改了 project root 卻沒設沙盒，排程（macOS / Windows 的狀態、安裝、移除、修復）與開機啟動一律拒絕並回報要設哪個變數，不會讀到或改到開發者自己的 LaunchAgent / Task Scheduler / 登入項目（Linux 只有手動設定，不受影響）。測試裡呼叫 wipe 一定要先設沙盒。
- 實作與失效模式清單見 `src-tauri/crates/vault-core/src/archive/wipe.rs` 檔頭。
- **沒做完時的提醒**（2026-11）：刪除失敗後在同一次呼叫裡放回原處、下一次啟動照紀錄放回、丟掉不屬於這個資料夾的紀錄、把不屬於存檔的檔案移到一旁，或建議檢查磁碟時，後端留一則提醒（`take_wipe_notice`，`wipe-rolled-back`、`wipe-record-discarded`、`wipe-files-displaced`、`archive-check-disk`），只能取一次。存檔打開後（或回到設定）視窗取走它，跳一則不會自己消失的警告，說發生了什麼、存檔現在怎樣；有路徑時可以在資料夾中顯示。刪除對話框自己失敗時也取走提醒：對話框已經說了「沒有刪除任何內容」，那一則就不再跳，其他照樣跳。`wipe-notice.spec` 驗兩種：同一次呼叫放回（只在對話框說）、放回到一半中斷再由下一次啟動放回（啟動後說一次）。

### 打不開存檔時（復原畫面）

啟動時先問後端 `get_archive_access`（契約見 `desktop-command-surface.md` §Group 5 archive recovery commands）。這一版不打開存檔時，整個視窗換成復原畫面（`src/app/shell/archive-access/`，App Lock 之後），不進主畫面也不進設定。每一種原因各有標題和說明：

- 較新版本的 PathKeep 改過、這一版讀不了，或讀得了但不能改：寫出這一版讀寫的格式和存檔需要的格式，下面是「檢查更新」。不提供修復或還原。
- 設定檔（`config.json`）讀不到（權限、磁碟）、不見了、壞了：讀不到的只請使用者檢查資料夾權限；不見或壞了的可以重建設定檔（存檔加密時要它現在的密碼，打錯就說不是現在的密碼、什麼都不寫；設定回到預設，App Lock 留著）或從安全副本還原。
- PathKeep 0.5 的存檔少了 Ask 對話的檔案（`derived/agent.db`）或網站分類、搜尋引擎規則與網頁正文那個檔案（`derived/intelligence.db`）：說少了哪一個，可以建一個空的（加密時要密碼），或從有它的副本還原；少了來源紀錄（`archive/source-evidence.db`）的只能從副本還原。
- 一次匯入、還原或更新的紀錄跟資料夾對不上、上一次的變更沒做完：說明資料都還在；細節寫出那份紀錄，把它移出資料夾再重新啟動 PathKeep，或從副本還原。要重新啟動，是因為打不開的原因在啟動時記下，「重新檢查」只重讀資料夾。
- 0.5.0 的交接（見下一節）還沒選：在打開存檔之前選。
- PathKeep 0.5 留下的「刪除所有資料」紀錄（`archive-wipe-confirmation-required`）：說明情況、建議先把資料夾複製到安全的地方，並可以「把刪除做完」。那次刪除是使用者自己在 0.5 開始的，做完是照他的選擇，卡在這裡反而更糟；只是紀錄證明不了它屬於這個資料夾，所以要再確認一次：確認框寫出資料夾的路徑（紀錄沒寫還剩哪些檔案，不另外列），要輸入跟「刪除所有資料」同一個字（`DELETE`，每種語言都一樣）才按得下「永久刪除」（`confirm_interrupted_wipe`）。做完後跟「刪除所有資料」一樣回到設定；後端只回應復原指令時先「重新啟動 PathKeep」。這是復原畫面上唯一會刪資料的動作（2026-11-22 決定；之前只說明、不提供）。
- 用復原模式啟動（`--archive-recovery`）：說只有復原可用，可以還原、準備給 0.5.0，或重新啟動照常打開。

畫面下方有資料夾路徑與細節（錯誤代碼原文），都可以複製，以及「重新檢查」。從安全副本還原只列能還原瀏覽紀錄的副本；存檔加密時要它現在的密碼（存檔保留自己的加密與密碼，用戶 2026-11-15），副本的密碼另一欄；現在的密碼打不開存檔時，可以展開「用這份副本的加密還原」，勾「Agent 對話從空的開始」才按得下（後端 `useCopyEncryption`）。修好之後一律是「重新啟動 PathKeep」。復原模式下後端只回應復原用的指令，所以進度條不寫百分比、路徑只能複製，不能在檔案管理員中顯示。`archive-refusal.spec` 驗較新版本（畫面、重新檢查與再一次啟動都不改資料夾裡任何一個檔案）、設定檔不見（重建、打錯密碼不寫、重啟後所有瀏覽紀錄與對話都在）、這一版無法重播的匯入紀錄（不改任何檔案，紀錄移走、重新啟動後照常打開）、設定檔壞了時從副本還原（存檔保留現在的密碼與 App Lock，打開後是副本的瀏覽紀錄）、0.5 少了 Ask 對話檔（建空的、重啟後照常升級）、0.5 沒做完的刪除（啟動、打開確認框再取消、打錯字都不刪任何東西；輸入 `DELETE` 才刪，之後回到設定）。

### 退回 PathKeep 0.5.0

「設定 › 儲存」的「退回 PathKeep 0.5.0」→「準備…」先預覽，什麼都不動：0.5.0 看得到所有瀏覽紀錄（包括這一版備份的）並能繼續備份；看不到 Agent 對話，它們搬到資料夾旁邊的哪個資料夾、多大；這一版做的、0.5.0 用不了的安全副本與搬家檔也一起搬過去（逐一列出），0.5.0 做的留在原地；0.5.0 的「刪除所有資料」碰不到那個資料夾；對話保留現在的密碼；有語意索引時說它多大、會刪掉（0.5.0 讀不了這一版的，也留不住還沒搬完的 v0.5 索引），0.5.0 會重新建一份、每個頁面再送一次給嵌入模型，建好之前搜尋只照字詞找；之後再開這一版時會問要不要拿回來。按「準備給 PathKeep 0.5.0」才搬，之後這一版不再用這個存檔，視窗換成「已準備好給 PathKeep 0.5.0」，說結束這一版、安裝並打開 0.5.0；改變主意的話，展開後可以就地拿回。資料夾旁邊在另一個磁碟、存檔不是這一版的格式時，預覽就說不能準備。

下一次開這一版，打開存檔之前先問：「把它們拿回來」（對話回到存檔裡，用存檔現在的密碼；在 0.5.0 改過密碼的，另填準備時的密碼），或「不要它們，從空的開始」（存檔照常打開、沒有 Agent 對話，那個資料夾留在原地、PathKeep 不再打開它）。選了後者時設定是 0.5.0 留下的那份，所以 Agent 對話是關著的，跟從 0.5 升級上來一樣：新的對話不會備份，要在「設定 › 管理資料類型」或首頁的 Agent 對話介紹卡預覽後重新打開（關著時空間切換器裡沒有 Agent）。Agent 工具會自己刪掉舊對話，沒注意到就會丟，所以選項說明在選之前、完成訊息在選之後都講這件事。不替使用者自動打開，因為打開 Agent 對話一定要先預覽要存哪些（Claude 2026-11-27 定）。不選就關掉，什麼都不變。準備到一半停下時先「把準備做完」。拿回來之後，搬過去的安全副本照樣列在還原清單上，寫出它們現在在哪裡。`rollback-v05.spec` 驗這一版這邊：預覽列的跟真正搬的一致、準備後磁碟上的設定檔是 0.5.0 的樣子、打錯密碼不動、拿回來後所有瀏覽紀錄與對話都在、不拿回來的選項先說新對話不會備份、之後 Agent 對話關著而且是空的、那個資料夾原封不動。0.5.0 本身打開準備好的存檔，由 Rust 測試用 0.5.0 的正式版驗。

舊版基於 S3 的 cloud backup 已在 2026-05-25 移除（feedback-2026-05-25 §2.2），所有 `preview_remote_backup` / `run_remote_backup` / `verify_remote_backup` / `store_s3_credentials` / `clear_s3_credentials` command、`RemoteBackupConfig` schema 與相關 Settings UI 一併刪除。

---

## 5. 安全與加密

**作為**用戶，**我想要**可以選擇加密我的 archive 數據庫，**以便**就算有人拿到我的硬碟也讀不了我的瀏覽紀錄。

### 需求要點

- 加密方案：
  - 使用隨機數據庫金鑰，由用戶主密碼經 Argon2id 導出的金鑰包裝。
  - 包裝後的 data key 存在 `archive/keys.envelope`；App Lock 的 passcode hash 存在 app root 的 `app-lock-passcode.json`（`vault-core/src/app_lock.rs`）。
- 可選擇把便利解鎖信息存入系統 keyring（macOS Keychain, Windows Credential Manager, Linux Secret Service/KWallet）。
- 輸入存檔密碼的畫面（2026-11-15）：只有後端說密碼不對（`archive-password-wrong`）時才說密碼不對、清掉欄位。其他打不開的原因（少了一個資料庫、紀錄對不上資料夾、存檔正在忙）說「PathKeep 無法打開存檔」並附上原因，密碼留在欄位裡，排除問題後按 Enter 再試；之前一律說密碼不對，使用者會一直重打密碼。`security.spec` 移走一個資料庫驗這件事。
- 若使用者選擇記住 database key，PathKeep 只在啟動後的第一個 unlocked app session 讀取一次 keyring，之後把 active session key 保留在記憶體直到使用者手動鎖定 archive 或結束 app；不得在每次 shell refresh / status hydrate 時反覆重讀 keyring 並造成原生授權提示。
- 不加密模式也可以使用，但 UI 必須明確標示「數據庫為明文」。
- 選擇時兩邊的取捨都寫出來，由用戶自己評估（2026-12-05）。加密：其他程式和複製到別處的存檔都無法直接讀取，但備份比較慢。在用戶的 Mac 上用真實對話資料實測（含存完讀回檢查的版本），第一次備份約多花三成時間。不加密：備份比較快，用你的帳號執行的程式都能讀取。瀏覽器和 AI 工具自己的紀錄本來也沒加密，但它們刪掉的舊紀錄只留在存檔裡。預設仍是加密。
- Linux 沒有可用 keyring 時：仍允許加密模式，但每次啟動都需要輸入主密碼。不做弱保護 fallback。
- keyring unavailable、session locked、password-loss 風險與 rekey boundary 不能只留在 Security；Dashboard 與 Settings 也要保留可見 warning 與導向 Security 的修復入口。（v0.4：Home 的警告列，見 `screens-and-nav.md` Home；E2E `home-alerts.spec`。這台電腦沒有鑰匙圈時，兩則鑰匙圈的警告都不連到 Security——那裡的開關停用、修不了——「密碼只有你知道」改請使用者把密碼存在密碼管理器或寫下來。）
- 提供完整的 rekey 流程：更改密碼、明文→加密、加密→明文。
- 更改密碼與加密→明文都必須先輸入**目前的密碼**（2026-10-04）：後端用它解開 key envelope 驗證，錯了就拒絕（preview 與 execute 都檢查）。否則任何坐在已解鎖視窗前的人都能把 archive 換成自己的密碼或改成明文。明文→加密沒有目前的密碼，不需要。錯誤碼 `archive-password-required` / `archive-password-wrong`，契約見 `desktop-command-surface.md` §2026-10。
- 改密碼只原子替換 envelope，資料庫、搜尋檔案與 keychain data key 不變，也不在資料庫新增 run。模式切換完整複製四個資料庫，核對列數與內容摘要並重建搜尋後，以目的模式保存安全快照，才經 journal 換檔並記錄原生 `rekey` run；取消或中斷不會丟失原檔。
- 即使 archive 目前重新上鎖，Security 仍必須保留最近一次 rekey review 的時間、run id 與 safety snapshot path，避免 recoverability 線索只在 unlocked session 內短暫可見。
- **密碼遺忘等於數據丟失**：UI 中必須有明確、醒目的警告，要求用戶把密碼妥善保存，並且告知風險。

---

## 6. 審計與可信性

**作為**用戶，**我想要**能驗證我的 archive 數據完整性，**以便**確信數據沒有被篡改或丟失。

### 需求要點

- 每次備份 run 產生不可變的 manifest：
  - 上一個 manifest 的 hash
  - 來源文件的雜湊
  - 來源 schema 指紋
  - 各表的記錄數、insert/update 統計
  - 工具版本
  - 失敗原因（如有）
- Manifest 形成 hash chain（可審計的 append-only ledger）。
- 審計文字工件必須先作為普通檔案寫入本地 audit 目錄；Git 只是在可用時提供 optional local history，管理 manifests, schema snapshots, 排程設定草稿, 導入/匯出報告, 完整性報告。
- fresh install 預設啟用 best-effort optional Git history；未來若提供 UI 開關，開關語義也只能控制 Git commit layer，不能控制 audit artifact 是否寫入。
- 缺少 Git、Git repo 損壞或本機 policy 阻止 commit 時，不得讓已完成的 browser backup / import / doctor repair / retention prune 變成失敗；PathKeep 要保留 audit artifact，並在可回看的結果中暴露 optional Git history skipped warning。
- 主 archive、raw 快照、cache 和 staging 不進 git。
- Audit run detail 應直接暴露 manifest / artifact 路徑，並提供 open / copy path 動作，避免使用者自行猜測資料夾位置。
- Audit run detail 可以用 `Summary / Artifacts / Warnings` 分頁降低資訊牆密度，但 open / copy path 動作與 warning honesty 不能被藏起來或延後載入。
- Run 記錄的每一條 warning 都帶 code，run sheet 依 code 用使用者的語言寫成一句話（`src/features/backup/run-entries.ts`）：略過或失敗的進「警告」分頁，分頁上的數字就是清單長度；順利完成的附帶工作（搜尋詞、連結預覽、等背景工作恢復的索引）是 note，放在摘要下方，不算警告。有修法的附上動作（Safari 的「完全取用磁碟」權限、AI 設定、背景工作）。錯誤鏈這類證據保留原文顯示在句子下方；不認得的 code 與 code 化之前的舊記錄，顯示翻譯過的引言加原文，不會被丟掉。
- Backup 結束後的附帶工作（Insights 更新、語意搜尋索引、連結預覽、內容抓取）產生的 warning 也寫回同一筆 run（`append_run_warnings`），不能只出現在當次回傳的 report 裡。
- Doctor / 健康檢查命令：驗證四個 Turso 檔的完整性與 schema 版本、重新驗證 manifest 內容 hash，並把 outbox、快取統計與 canonical facts 比對。缺少引擎 `foreign_key_check` 時以明確關聯查詢檢查；不得把未檢查的項目宣稱為健康。
- Audit runs 以 ID 游標續讀；最近 12 筆是第一頁，不是完整歷史的上限。
- 原生 repair 可重建搜尋頁面摘要 / outbox 通知、快取總數和 import 可見筆數；不刪除或恢復可見 visits。回應須分別列出實際變更的數量。
- doctor / repair baseline 至少要涵蓋 missing import audit artifact、broken visibility references、stale derived state，並把 repair 本身寫回 unified `runs` ledger。
- local retention / prune 走 manual-first，但不是 hidden cleanup：Settings 必須提供 local snapshot / export / staging / quarantine 的 preview + explicit prune，並在 prune 後保留 run summary / manifest，而不是把 retention 寫成「只能自己去資料夾刪」。
- 「釋放空間」裡每份安全副本各自一列（哪次操作之前、建立時間、整份的大小），預設不勾，勾了哪份只刪哪份，最新的一份也一樣，沒有暗中保留哪一份的規則（2026-11-15 起；之前永遠保留最新一份能開的副本、其餘全刪，還原後剛做出的副本刪不掉，剛拿來還原的那份反而被刪）。「瀏覽器歷史檔的複本」那一列是備份時存下的瀏覽器歷史檔，和沒做完的安全快照（沒有封存證明），不含任何列出的安全副本。還原、匯入換下的存檔就算封存證明寫不成，也照樣自己一列，只在勾選時刪除，不會跟著那一列被刪。封存證明是新存檔裝好後重讀一遍副本寫的；那時讀取出錯（別的程式正佔著某個檔案、一次讀取失敗），副本照樣列在還原清單上，之後拿它還原時先補寫證明再照常檢查，讀得到就能還原，讀不到就在那時報錯、什麼都不改（2026-11-16 起；之前出錯一次就永遠標「無法用來還原」，當下也不說）。出錯的當下，還原或匯入照樣完成，完成的提示改成警告，說副本沒能檢查和原因，從它還原之前會先檢查；還原清單、復原畫面與「釋放空間」裡這份副本標「尚未檢查」，選了它時說明還原前會先檢查、讀不出來就不還原、存檔保持原樣。補寫成功之後就不再標。下次啟動才做完的安裝（當機之後）沒有人可以當下告訴，副本同樣標「尚未檢查」。只有設定檔讀不出來的（還原換下的是一份壞掉的存檔）寫不成證明，標示「無法用來還原」。勾了所有能還原的副本時，對話框說刪完就沒有副本可以還原了。顯示的大小就是會刪掉的大小，還原清單上的副本大小也是整份的；舊格式的副本連同 SQLite 留在旁邊的 `-wal` / `-shm` / `-journal` 一起算、一起刪。資料夾裡的符號連結只刪連結本身，不碰它指到的地方。執行時才列一次副本（拿到存檔操作閘之後），等待期間另一項操作剛做出的副本不會被一起刪；請求點名的路徑不是列出的副本就整個拒絕（`copy-not-listed`），什麼都不刪。
- prune snapshot artifact 時，PathKeep 會把對應 artifact path 從未來的 review surface 移除，但不刪除原本的 run summary / manifest / audit trail。
- 如果用戶已配置 GPG 簽名 commit，就沿用。
- support / release 診斷預設只導出 metadata-first 事實：run id、audit path、manifest path、platform state、build info、checksum 結果；不自動包含 canonical archive facts、raw snapshots、API keys 或 master password。
- packaged desktop build 必須持久化 Rust log、frontend log 與 latest crash report。panic / uncaught frontend failure 不可只留在 ephemeral console；Settings 至少要能顯示 log / crash-report 路徑並提供 open folder 動作。

---

## 7. 可擴展的記錄增強系統（Enrichment）

**作為**用戶，**我想要**我的歷史紀錄不只有 URL 和標題，還能附帶更豐富的上下文信息，**以便**搜尋和洞察功能更準確、更有價值。

瀏覽器原生提供的歷史紀錄信息非常有限（URL + title + visit time），但 URL 本身暗含了大量可提取的信息。

### 增強層級

**第一層：立即可用（不需要外部請求）**

- URL 結構解析：domain, subdomain, path tokens, query parameters
- Domain 分類：docs / forum / video / news / social / shopping / code 等
- 搜尋引擎 query 提取（從 URL 參數中解析 `q=`, `search_query=` 等）
- Transition / referrer 信息
- Favicon

**第二層：背景 content-fetch（W-ENRICH，已交付但 egress hard-default-OFF）**

- master switch `content_fetch_enabled` **預設 OFF**：開啟前完全不抓取網頁正文、不為它重新訪問使用者歷史 URL。
- 開啟後可抓取 readable text / meta description / OG tags；site adapters 解析結構化欄位。
- 連結預覽不在這層：它是另一個設定（`og_image.fetch_enabled`，**預設開**，見 [og-images.md](og-images.md)），只為 History 的預覽抓每頁的 HTML 找 og:image、再下載那張圖。onboarding 的完成步驟寫明「會下載每個頁面的預覽圖」，Settings → General 的「線上」分組可關。
- 邊界：triple consent gate（master + per-extractor + per-domain）、SSRF-guarded（每個 URL + redirect hop + sub-resource）、無 cookie/Referer/fingerprinting、per-host rate-limited、offline-first。詳見 [../architecture/ai-security-posture.md](../architecture/ai-security-posture.md) §4。

**第三層：基於 URL 的專屬 enrichment 插件**

- 設計為**可擴展的插件架構**：每個插件匹配一組 URL pattern，負責提取特定的結構化信息。
- 插件範例：
  - **arXiv 插件**：匹配 `arxiv.org/abs/*`，調用 arXiv API 獲取論文標題、作者、abstract、分類、發表日期
  - **GitHub 插件**：匹配 `github.com/*/*`，提取 repo description、language、stars、README 摘要
  - **YouTube 插件**：匹配 `youtube.com/watch*`，提取影片標題、頻道、時長、描述
  - **Wikipedia 插件**：匹配 `*.wikipedia.org/wiki/*`，提取文章摘要
  - **Stack Overflow 插件**：匹配 `stackoverflow.com/questions/*`，提取問題、最佳答案摘要
  - **HN 插件**：匹配 `news.ycombinator.com/item*`，提取討論主題和熱度
- 插件以 trait / interface 的方式定義，第三方可以貢獻新的插件。
- 用戶可以在設定中啟用/禁用個別插件。
- 插件的增強結果存入統一的 enrichment 表，以 JSON 格式保存，欄位隨插件不同而不同。

**第四層：未來擴展 — 瀏覽時即時捕獲**

- 未來可能透過瀏覽器擴充套件在瀏覽時即時抓取頁面內容。
- Schema 預留 `content_source` 欄位標記來源（`plugin`, `refetch`, `realtime_capture`），讓即時捕獲的數據可以取代 refetch 結果。

### 設計原則

- 所有 enrichment 都是**非阻塞的** — 核心備份流程不依賴 enrichment 成功。
- Enrichment 結果和原始歷史紀錄鬆耦合 — 存在獨立的表中，以 history_id 關聯。
- Enrichment 可以隨時重跑 — 插件升級後可以重新增強舊記錄。
- Enrichment 的版本和來源有記錄 — 知道每條增強是哪個插件、什麼時候產生的。
- 調用外部 API 的插件必須內建 **rate limiter** — 避免觸發 API 速率限制。重試策略由 Job Queue（見 [intelligence.md](intelligence.md) 7.6）統一管理。

### M4-A / v1 已落地邊界

- 2026-06-22 content-fetch shipped note：W-ENRICH 已交付 content-fetch（readable text / og:image / site adapters），取代上面 2026-04/05 的「readable-content-refetch deferred、UI 顯示 `Coming in v0.3`」結論。但 egress **hard-default-OFF**（`content_fetch_enabled` 預設關），開啟前 content fetch 沒有任何網路存取（連結預覽另計，見上一節）。
- content-fetch 的 contract：只寫入 derived enrichment / insight tables（capped `enrichment_summary` 進 intelligence DB、raw body blob 進 `sidecars/intelligence-blobs/` content-addressed，隨搬家檔一起搬），不能修改 canonical `visits` / `downloads` / `search_terms` / `manifests`。
- manual backup / import 完成後不應同步阻塞等待 enrichment 或 insights rebuild。每次改變了 archive 的備份或匯入之後，洞察的更新自動排進背景佇列（只重算有新造訪的設定檔），備份不等它；Settings → Background work 顯示佇列、可暫停，也能整個重建。
- content-fetch 的 freshness window（負緩存退避）、client timeout、redirect policy（每 hop SSRF-guarded）、failure taxonomy（PDF / sign-in redirect / rate-limit 等人話邊界）與 site adapters 都已落地；詳見 [og-images.md](og-images.md) 與 [../architecture/ai-security-posture.md](../architecture/ai-security-posture.md) §4。
- Settings 必須提供 plugin version、queue、freshness、derived tables、storage impact、latest growth signal，以及 `rebuild derived state` / `clear derived state` controls。`clear derived state` 只能清除 enrichment / insight tables，不可影響 canonical archive facts 或 rollback ledger。
- 第三方 plugin API、獨立 enrichment queue、以及 provider-specific structured plugins 仍在後續 M4 work 中，不應假裝 v1 已經完整落地。

---

## 8. App Lock（應用程式鎖定）

**作為**用戶，**我想要**在啟動和閒置後要求解鎖才能存取 PathKeep，**以便**即使電腦未鎖定，別人也無法瀏覽我的歷史紀錄。

### 需求要點

- App Lock 是 **UI session lock**：啟動時、手動鎖定時，以及可配置的閒置逾時（預設 5 分鐘，可調 1–60 分鐘）後出現。
- Trusted native scheduled-backup worker 是安全例外：它不渲染或回傳 archive data，因此不受 UI session lock 阻擋；archive encryption / keyring 邊界仍完整適用。App Lock 不得讓使用者已安裝的自動備份永久停擺。
- 目前 shipped unlock path 是 **app-lock passcode + macOS Touch ID**。
- Touch ID 只在 macOS 上作為真正可用的 session unlock path；Windows / Linux 不顯示任何生物辨識控制項（後端回報 `unsupported`），不可假裝已有 native biometric parity。
- biometric toggle 是 authoritative user preference：若使用者在 Settings 關閉 biometric unlock，lock screen 不得再顯示 Touch ID / biometric CTA，backend 也不得繞過設定直接允許 biometric unlock。
- 目前不 shipping 獨立 PIN mode；passcode 是唯一正式的解鎖憑證。
- Lock screen 顯示 PathKeep branding、passcode prompt；使用者在 Settings 開了 Touch ID 時有「用 Touch ID 解鎖」按鈕（Touch ID 暫時不可用時停用並說明改用 passcode；取消提示不算錯誤）；「忘記密碼？」展開後顯示 recovery hint（沒有就說沒有）、說明 App Lock 只擋住這個視窗、archive 與其密碼不受影響，以及唯一誠實的出路：關掉 PathKeep，把 `config.json` 裡 `appLock.enabled` 改成 `false` 再打開，附 config 路徑與「在 Finder 中顯示」。鎖定畫面上沒有重設按鈕：能在鎖定時運作的重設等於沒有鎖。
- 鎖定時必須阻斷 shell rendering、desktop query/read commands，以及 MCP 的 history query surface；不能只靠前端遮罩。安全例外 surface 只保留 lock status、unlock、config-path recovery 與非資料型 diagnostics。
- Settings 的 App Lock panel 必須包含：enable / disable toggle、idle timeout、Touch ID toggle（只在 macOS 出現；暫不可用時不能打開、但能關掉，並說明原因）、passcode set / update / clear、passcode 對話框裡可選的 recovery hint（更改 passcode 時帶入已存的 hint，避免被清掉；passcode 列顯示目前的 hint）、`Lock now`。不顯示 config path 與上次解鎖時間（2026-10-04 用戶選 [trade-off](../design/app-lock-panel-tradeoff.md) 選項 B）。
- Touch ID 是否可用只在開關從關到開時檢查；之後 Touch ID 暫時不可用（例如闔上筆電）不影響其他設定的儲存，解鎖時自然退回 passcode。
- shared profile scope 仍然只是 viewer / filter contract，不會因為 App Lock 而升級成真正的 per-profile partition。

### 與 Archive Encryption 的區別

| 層級           | 保護對象              | 啟用條件             | 密碼遺失後果                      |
| -------------- | --------------------- | -------------------- | --------------------------------- |
| **App Lock**   | UI session            | 用戶在 Settings 啟用 | 重置 App Lock 不影響 archive 資料 |
| **Encryption** | 資料庫檔案（at-rest） | 用戶在 Security 啟用 | 密碼遺失 = 資料丟失               |

- 兩者可獨立啟用、也可同時啟用。
- App Lock 的密碼可以和 encryption 主密碼不同，但 UI 必須清楚提示用戶此區別。

### 平台考量

| 平台        | 目前 shipped unlock path | truthful stance                                                                                    |
| ----------- | ------------------------ | -------------------------------------------------------------------------------------------------- |
| **macOS**   | passcode + Touch ID      | Touch ID 現在可用於解鎖當前 UI session；passcode 仍是 required fallback，不取代 archive encryption |
| **Windows** | passcode                 | Windows Hello 尚未接進目前 build；Settings / lock screen 不顯示生物辨識控制項                      |
| **Linux**   | passcode                 | 維持 passcode-only；不顯示也不宣稱有 biometric 支援                                                |

- `PG-RD-PLAT-006` 已定案：App Lock 保護的是 UI session 與 read/query surface，不是 database key；macOS Touch ID 的 additive amendment 見 [ADR-007](../architecture/decisions/007-macos-biometric-session-unlock.md)，session-only boundary 本身仍以 [ADR-005](../architecture/decisions/005-app-lock-session-boundary.md) 為準。

### 導航規則

- 畫面與導航結構 → `docs/design/screens-and-nav.md` §App Lock
- 決策記錄 → `docs/architecture/decisions/005-app-lock-session-boundary.md`
- 2026-10 介面：Settings → Security 的 App Lock 分組（`src/features/settings/security-section.tsx`、`passcode-dialog.tsx`）、鎖定畫面 `src/app/shell/lock-screen.tsx`（`touch-id-unlock.tsx`、`forgot-passcode.tsx`）。取捨記錄見 [app-lock-panel-tradeoff.md](../design/app-lock-panel-tradeoff.md)（2026-10-04 定案，選項 B）。
