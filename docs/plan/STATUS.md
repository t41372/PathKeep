# STATUS.md — 當前工作

> Agent 每次開工讀這個檔案。一次只做第一個 `[ ]` work block。
> 2026-10 之前已完成的 blocks 見 `CHANGELOG.md`，或 git 歷史裡舊版的本檔（`main` 上的 `docs/plan/STATUS.md`）。

**當前 Milestone：M19 — 多種資料類型與 Agent 對話（v0.6.0）**（M18 Frontend redesign 已隨 v0.5.0 完成）

> 用戶 2026-11-16：不發 v0.5.1、v0.5.2，下一個發布就是 v0.6.0，landing page 跟它一起上線。v0.5.x 準備好的 Windows 修正都已在這條分支（BACKLOG `WORK-WINDOWS-FLUSH-V05`）。

---

## v0.6.0 發布前要做完的事（2026-11-18 排定）

> 用戶 2026-11-18：「我們手上沒有任何東西打算拖延到 v0.6.0 之後。所有規劃中的，還沒合併的，打算做的東西，沒有任何一項是允許拖延到 v0.6.0 之後的。」其他分支不單獨發布，全部合併到這條分支，一起發 v0.6.0。
> 「完成」只用在使用者在 app 裡真的能用、有 E2E 證明的東西。後端或程式庫寫好、前端沒接上，對使用者來說不存在。
> 現況（2026-11-18）：Agent 對話在 app 裡還完全不能用，不能備份、看不到、搜不到。核心程式庫與存檔格式是 Codex（GPT）寫的，還沒接進 app。存檔底層也還差幾項，列在第 2 組。

分工（用戶 2026-11-18）：後端程式由 Codex `gpt-6.2-astra`（high）寫；UI 由 Claude 寫。Codex 的回報不當作結果：看 diff、自己跑 gate。

> 用戶 2026-11-20：「後端先放著吧。見好就收，如果還有缺口我們未來再審查，先把整個東西做完。所有新的極端情況都不修了，只記錄。我要看到整個應用程序完工，e2e 測試完整，而不是讓你花一週的時間死嗑在斷電或是某些從來不會遇到的極端情況。」
> 同一天又說：「夠了，所有接下來的 code review 全部取消，我們不這麼 review 了。我們記錄下 review 塊，等全部工作完成之後再分範圍去 reivew，而不是做完一塊就 review 一次然後跑測試。」
> 所以從 2026-11-20 起：做完一塊就審查的做法取消，要審的範圍記在 BACKLOG 的 `WORK-V060-REVIEW-BLOCKS`，全部做完再審；新發現的極端情況（當機落在兩個交易之間、Time Machine 或同步工具放回舊檔、手動改檔等）只記進 BACKLOG，不寫程式；後端只做畫面與功能需要的部分。順序：先用完整 E2E 驗證現有的東西，再做第 4、5 組還沒有的功能（每項都要 E2E 證明），最後才看第 6 組：逐項判斷，正常使用會碰到的錯才修，其餘只記錄。`WORK-AH-EVIDENCE-LINEAGE` 因此擱置（見 BACKLOG）。

依序做。每一項做完才打勾，沒做的不默默略過。

### 0. 整合分支自己

- [x] 改密碼測試在 Windows 上讀鎖檔的修正（`read_unless_locked`）：完整 gate、提交、推上去、Platform Native 再跑一次。2026-11-18 在 boxd 上完整 gate 通過、已推上去；Platform Native 上 Windows 只剩已知的模型換檔測試失敗（`WORK-WINDOWS-MODEL-REPLACE`，它失敗後同一個 crate 後面的測試檔不會跑，所以排在前面修）。之前的經過：2026-11-16 那次 gate 跑到 E2E 第 89 個時 session 結束被中斷，沒有跑完。2026-11-18 第一次重跑在 E2E 第一個 spec 結束：測試 app 的視窗在螢幕上被關掉（見下一項），不是程式的問題；再跑一次。
- [x] 完整 gate 與 E2E 改在 boxd（Linux）上跑，不在用戶的電腦上跑（用戶 2026-11-18）。腳本在交接資料夾的 `boxd-gate/`：同步原始碼、照 CI 的方式跑 `bun run check`、取回紀錄。這台 Mac 只跑不開視窗的輕量檢查與單項 Rust 測試。
- [ ] E2E 的測試 app 不再到螢幕最前面開視窗（`WORK-E2E-WINDOW-OFF-THE-DESKTOP`）：發布前在 macOS 上跑那一次 E2E 之前做好。 程式 2026-11-25 寫好（Codex 寫，Claude 剪掉多做的一條結束路徑）：macOS、Windows 上 E2E 啟動的 app 帶 `--e2e-hidden-window`，主視窗建好但不顯示、不搶焦點，macOS 上也不出現在 Dock；Linux 照舊顯示，真視窗的 spec 要用它。做法寫在 `owner-process.md`。還沒在 macOS 或 Windows 上跑過，發布前 macOS 那一輪看到才勾。

### 1. 把其他分支合併過來

每條：審查 → 驗證 → 修 → 合併並解衝突 → 完整 gate → 刪掉它的 worktree。

- [x] `feat/semantic-progress-investigation`（2 個 commit，Codex 寫的）：語意索引進度「644 / 94」的第一輪修正。Codex astra（xhigh）審查 9 條，逐條驗證後修了該修的（同一個 session），每個修正都試過改壞後測試會紅。2026-11-18 合併，boxd 完整 gate 通過（E2E 144 + 10 + 1），已推上去。審查留下、不在這次修的在 `WORK-SEMANTIC-FOLLOWUP-AUDIT`。
- [x] `fix/window-controls-every-screen`（5 個 commit；2026-11-18 審查 8 條、驗證、修正、合併，同一次 gate 通過，worktree 已刪）：Windows、Linux 每個畫面都有視窗按鈕、按著移動才拖動、存檔更新途中結束先問、更新途中被結束的測試。衝突在 `vault-core/src/vault.rs`、`app-frame.tsx`、`nav-rail.tsx`、`playwright.config.ts`、`screens-and-nav.md`、STATUS、CHANGELOG。`vault.rs` 與外框正是 Agent 對話要改的地方，所以排在動工之前。
- [x] Dependabot PR #28（11 個 JS 套件的小版本）：2026-11-18 在這條分支上照做了一次，同一次 gate 通過。PR 本身等這條分支回到 main 時由 Dependabot 自己關。
- [x] 量測語意索引更新的時間（審查修正時答應的，Codex 給的讀寫次數是從程式推算的，不是量的）：在 boxd 上、同一台機器、修正前後兩版交替跑，大的合成存檔上「什麼都沒變」的一次更新要多久、到讀第一批造訪之前要多久、存檔讀取與洞察資料庫寫入各幾次；再加幾十筆造訪後的一次更新，以及任務結束時自動排的下一個任務有沒有多走一遍。數字寫進 CHANGELOG 才算完。1440 萬筆那一檔看機器磁碟放不放得下，放不下就寫明量到多大。進度（2026-11-18）：第一次量的時候測試存檔放在 boxd 的 `/tmp`，那是記憶體檔案系統，所以 100 萬筆那組數字量的是記憶體上的讀寫，1440 萬筆那次在 8 GiB 限制下因為存檔本身佔滿記憶體被系統結束（程式自己最多用 0.95 GB）。兩組都改放磁碟重跑中。 完成（2026-11-19）：100 萬筆時 v0.5.0 約 35 秒、候選版約 19 秒；1440 萬筆在 8 GiB 下 v0.5.0 823 秒、候選版 452 秒；數字與做法見 CHANGELOG `WORK-SEMANTIC-UPDATE-TIMING`。讀取與寫入交易次數沒有計，理由寫在那裡。
- [ ] `feat/landing-page`（PR #25）：頁面本身做完了，缺 Agent 空間的介紹、圖片與 demo，要等第 4 組的畫面做出來。排在第 7 組。
- [x] `fix/windows-flush-v05`：內容已全部在這條分支（2026-11-16 逐項對過），分支不合併。

### 2. 存檔角色收尾（`WORK-VAULT-STORE-ROLES`，細節在下面那一塊）

- [x] 程式庫接上存檔：`agent_history::Archive::attach` 用 owner 開好的 Store 與存檔的金鑰；`Vault::agent_history()` 每一代存檔一個。方案第五步明列，之前沒做也沒記。現在 app 存檔裡的兩個 Agent 資料庫永遠是空的。 E2E 通過：備份的對話寫進 app 的存檔、清單讀得到；搬家匯入、退回 0.5.0 再收回之後照樣讀得到（`agent-backup-1-first-save.spec`、`import-keeps-conversations.spec`、`rollback-v05.spec`；o16 Linux，2026-11-23）。
- [x] 生命週期測試用真正的對話資料（方案 T06）：用程式庫備份合成的工具檔（多段的大檔、之後消失的來源、星號、標題、垃圾桶），走過快照與還原、開關加密、改密碼、搬家匯出與匯入、重開；每一步之後對話清單、使用者狀態、原始位元組逐一相同、搜尋找得到，加密時資料夾裡沒有明文。現在只在每個資料庫放一個標記字串。做了（隨第 5 組與修復那兩塊加上，2026-11-25 核對後勾掉）：`vault-worker/tests/vault_lifecycle/conversations.rs` 用程式庫備份合成的 Claude Code、Codex、Pi 檔（Codex 的檔案跨過原始切片的邊界、一個來源之後被刪掉、加星號、改標題、丟垃圾桶），明文與加密各走一次：重開與改密碼、開關加密與安全快照與還原、搬到空的資料夾與已有存檔的資料夾、刪除所有資料。每一步之後比對對話清單與使用者狀態、每個來源每個版本的原始位元組、每個字的搜尋結果數；加密時掃過資料夾裡每個檔案，找不到對話的明文。o48 Linux 通過。
- [x] 對話資料庫壞掉時瀏覽紀錄照樣打開（方案 T12）。現在 `Vault::open` 一次開全部資料庫，對話的壞了整份打不開。 E2E 通過：清單用的檔案壞掉、存對話的檔案整個壞掉、其中一頁壞掉時，瀏覽紀錄照樣打開、造訪數不變（`repair-1-rebuild.spec`、`repair-2-from-copy.spec`、`repair-3-start-fresh.spec`；o16 Linux，2026-11-23）。
- [x] 拒絕的狀態交給前端（方案 T21）：能開／拒絕（讀不了、改不了分開）／需要復原／還沒初始化，指令與 dev bridge 一致。現在只有系統對話框。 E2E 通過：讀不了、改不了、需要復原、還沒初始化四種狀態都經 dev bridge 的 `get_archive_access` 驗過，系統對話框換成了畫面（`archive-refusal.spec`；o16 Linux，2026-11-23）。
- [x] 升級進度照實回報（方案 T13）：查建立新資料庫那一步的回報，缺的補上。查過，沒有缺的（2026-11-25）：從 v0.5.0 升上來，瀏覽紀錄的資料庫沒有新的遷移步驟，只多建兩個空的 Agent 對話資料庫，幾毫秒就好。建立不算更新：不顯示更新畫面，結束時也不問，因為沒有動到使用者的資料（`vault-store/tests/migrations.rs` 的 `an_open_tells_the_owner_before_it_updates_a_database_and_at_no_other_time`：建立時不通知，有舊版本要升或做到一半的回填時在改之前通知一次）。做到一半被結束的升級下次接著做完（`store_schema/tests/killed_upgrade.rs`，明文與加密各一，真的把程序殺掉）；正在升級時結束要先問（`quit_tracking.rs`）；更新版本寫的存檔每個入口都拒絕且不改檔案（`vault-worker/tests/root_admission/`）。都在 o48 Linux 通過。v0.5.0 的存檔實際打開一次、第二次打開什麼都不寫，由 `upgrade-v05.spec` 驗。
- [x] 真正的 v0.4.0、v0.5.0 程式實測補上加密的存檔（方案 T19；2026-11-16 只做了 Linux 上不加密的）。2026-11-25 在 boxd（Linux）上做了：這一版的 app 用現在的程式各做一份加密與不加密的存檔並備份一次（加密的那份，一般的 SQLite 讀不了它的造訪資料庫）。再用 v0.4.0、v0.5.0 自己的 `.deb` 對每一份跑 worker 的 `ping`、`doctor`、`backup`、`backup --due-only` 與桌面程式。兩種模式結果一樣，也跟 11-16 那次一樣：桌面程式讀設定時就停下（`parsing config json`，結束碼 101），worker 的指令因為沒有擁有者而失敗；存檔只多了擁有者鎖檔裡的 pid 和 v0.4.0 的 `stronghold-salt.txt`（這一版認得的檔案），其他每個檔案的雜湊都沒變。結果寫進 `archive-compatibility.md`「What is proven」；腳本與紀錄在交接資料夾的 `c10/`。
- [x] 這一塊的 CHANGELOG（2026-11-25）。

### 3. 程式庫已知的兩個 bug（`WORK-AH-REVIEW-FOLLOWUPS`；用戶 2026-11-13：清單和搜尋接上之前修好）

- [x] 接續鏈繞成圈時，整份存檔的備份、搜尋、驗證都失敗。修好了：讀到第一個重複的來源就停，已讀到的留著，那幾段對話標成不完整並回報 `lineage_unresolved`，其他照常備份、搜尋（`agent-history/tests/lineage_ambiguity.rs` 的 `native_cycle_keeps_each_conversation_readable`：兩個互指的 Codex rollout 加一段正常的；o48 Linux，2026-11-25）。沒有 E2E：只有工具檔案被改壞才會繞成圈，正常使用碰不到（用戶 2026-11-20：這類情況不另外做）。
- [x] `archive/comparison.rs` 清單比版本短時 panic。修好了：切片清單比版本短、或候選版本已經不在資料庫裡時，回報那個來源的存檔損毀，保留原本的那一份（`archive/damage_tests.rs` 的 `damaged_source_missing_slice_is_an_integrity_error`、`damaged_source_missing_candidate_revision_is_an_integrity_error`；o48 Linux）。沒有 E2E，理由同上：只有存檔損毀才會碰到。
- [x] 那一塊其餘待重現的項目。四項都查過：三項重現後修好（長大後改成另一個來源前綴的複本、過期附件記成 `missing`、寫入成功但鏡像或回收失敗時不再回報失敗），一項排除（接續邊界的快取鍵不必含繼承筆數：那個數字讀自上一份自己的第一筆，不同就是不同版本）。測試在 `retire_copy.rs`、`attachment_line.rs`、`damage_tests.rs`，o48 Linux 通過。

### 4. Agent 對話做進 app（每一步都要前端接上、E2E 證明）

- [x] 讀取模型與查詢（`WORK-AH-READ-MODEL`）：對話摘要、大綱、每一輪的事實、專案歸類；清單翻頁、閱讀器、搜尋、洞察。 o16 Linux，2026-11-23：清單、閱讀器、大綱、搜尋、專案、洞察的 E2E 通過（`agent-chats-1-list.spec`、`agent-chats-2-reader.spec`、`agent-chats-4-search.spec`、`agent-chats-6-projects.spec`、`agent-insights-1-report.spec`、`agent-insights-2-project.spec`）；缺：備份進行中清單翻頁不失效、搜尋照樣回答的 E2E；第 3 組併在這一塊，還開著。 2026-11-27 核對：缺的兩項已有 E2E，`agent-backup-1-first-save.spec` 在第一次備份還在發布對話時，驗每一頁都照前一頁給的游標回答、搜尋照樣答到最後；第 3 組已做完。o71 Linux（2026-11-26）通過。
  - [x] 紀錄與閱讀器後端：摘要和分組分頁、每輪事實、閱讀器視窗與標記操作（命令已寫好、Rust 測試通過；畫面的 E2E 在 Linux 通過才勾）。[命令與資料契約](../architecture/desktop-command-surface.md#conversation-list-and-reader)。畫面與 E2E 在 `WORK-AH-SCREENS`。 畫面 E2E 通過（`agent-chats-1-list.spec`、`agent-chats-2-reader.spec`、`agent-chats-3-marks.spec`；o16 Linux，2026-11-23）。
- [x] 接進 app（`WORK-AH-APP-SURFACE`）：啟用的預覽（PME）、每個空間的立即備份、進度與取消、背景任務共用的讀法、設定、排程與選單列。 背景任務推送與收起、初次設定草稿、匯出進度與取消的[後端契約](../architecture/desktop-command-surface.md#tasks-first-run-choices-and-export-control)已提供，畫面接線與 E2E 另驗。 o16 Linux，2026-11-23：啟用預覽、每個空間與 ⌘K 的立即備份、進度與取消、背景任務頁、設定的 E2E 通過（`spaces-agent-preview.spec`、`agent-backup-1-first-save.spec` 到 `agent-backup-5-pause-off.spec`、`agent-sources-4-palette.spec`、`shell-1-tasks.spec`、`shell-5-ledger-tasks.spec`、`agent-chats-8-settings.spec`）；缺：選單列的備份涵蓋 Agent 對話、排程真的備份 Agent 對話（Linux 不裝排程，`shell-4-schedule.spec` 在 Linux 只走手動設定那條）、結束前詢問列出 Agent 的工作，這三樣沒有 E2E。 2026-11-27 補齊：排程喚醒也備份 Agent 對話，E2E 照 launchd 的方式直接執行 `backup --due-only`，Linux 上也驗得到（`shell-6-scheduled-agent-backup.spec`）；另外兩項其實已有 E2E，上面寫舊了：選單列的「立即備份」兩種資料都備份（`shell-1-tasks.spec`），結束前詢問列出 Agent 的備份與索引工作（`agent-backup-3-second-backup.spec`、`agent-ai-3-index-tasks.spec`）。完整檢查通過（o86 Linux，2026-11-28：格式、lint、翻譯、型別、單元、建置、全部 Rust 測試；最後一個 E2E 測試修好後 o87 重跑格式、lint、型別、建置與全部 E2E，303 過、1 略過）。
- [ ] 存檔大小（`WORK-AH-ARCHIVE-SIZE`）：拿掉讀取模型的內容副本、搜尋只收對話、改格式不壞資料、大小預算與新的估算。驗收暫停到這一項做完。
- [x] 啟用預覽的「存檔預計多出」改用 Linux release 實測的分角色比例，普通檔與原生壓縮檔分開計算，保留「估計」（後端改好；啟用流程的 E2E 通過才勾）。[量測方法與結果](../architecture/research/agent-history/preview-growth.md) E2E 通過：三個角色各自照比例算、普通檔與原生壓縮檔分開、畫面寫「估計」（`spaces-agent-preview.spec`；o16 Linux，2026-11-23）。2026-11-23 取消打勾：係數來自短訊息的合成資料，真實對話估成 130 GB（照現在的寫法實際約 44 GB）。在 `WORK-AH-ARCHIVE-SIZE` 用新的產生器重新校正。2026-11-25 重新校正為第一次備份的實測增量（Linux，留出的那組種子誤差 −0.28% 到 +2.52%），`spaces-agent-preview.spec` 在 o48 通過；用戶 2026-11-25 在驗收用的 app 上看過新手引導的估計，跟預期差不多。
- [x] 存檔裡已經有對話時，不必啟用備份就看得到（Claude 2026-11-18 定）。現在「Agent 對話開不開」是每台電腦自己的選擇，搬家檔與還原都不帶，新電腦預設關，關著時整個空間藏起來；啟用又要求這台電腦上讀得到工具資料夾。所以存檔搬到沒裝工具的新電腦，搬過去的對話會看不到。改成兩件事分開：從這台電腦備份（照舊，要走預覽與啟用）；看存檔裡已有的（跟著資料走：這台電腦沒做過選擇、存檔裡有對話，就是「暫停」：看得到、搜得到、不備份）。使用者自己關掉的維持關閉，匯入的預覽要講明對話會留著但藏起來。 後端的還原、搬家、換安裝與明確關閉已有 lifecycle 測試；畫面驗收留給 E2E。 o16 Linux，2026-11-23：沒選過的電腦打開帶對話的搬家檔，對話是暫停：看得到、搜得到、不備份，匯入檢查事先講明（`agent-view-only.spec`）；缺：使用者自己關掉時，匯入檢查寫「保留，不顯示」、匯入後維持關閉的 E2E。 2026-11-27 核對：缺的那項已在 `agent-view-only.spec`：手動關掉後再開搬家檔，匯入檢查寫「保留，不顯示」，匯入後維持關閉、不在切換選單裡，每段對話只有一份。o71 通過。
- [ ] Agent 空間的畫面（`WORK-AH-SCREENS`）：洞察、紀錄與閱讀器、專案、備份、設定、啟用流程、背景任務頁。 o16 Linux，2026-11-23：洞察、專案、備份、設定、啟用流程、背景任務頁的 E2E 通過（`agent-insights-1-report.spec` 到 `agent-insights-4-alerts.spec`、`agent-chats-6-projects.spec`、`agent-backup-1-first-save.spec` 到 `agent-backup-9-replaced-folder.spec`、`agent-chats-8-settings.spec`、`spaces-agent-preview.spec`、`onboarding-agent.spec`、`shell-1-tasks.spec`）；下面還有一項沒勾（「在 Finder 顯示」選中檔案，要在 macOS 那一輪看）。
  - [x] 紀錄（對話清單）與閱讀器：清單、篩選、排序、分組、右鍵選單、閱讀器的目錄、資訊面板、原始紀錄、subagent、版本切換、標記操作。畫面做好了（150a24d0），E2E 專案 `agent-chats` 第一次在 Linux 跑就有失敗，全部通過才勾。 E2E 通過（`agent-chats-1-list.spec`、`agent-chats-2-reader.spec`、`agent-chats-3-marks.spec`；o16 Linux，2026-11-23）。
  - [x] 紀錄的搜尋與閱讀器的「在這段對話裡找」、⌘F（搜尋後端做好後；加星後的「搜尋還找得到」提示要等它）。 o16 Linux，2026-11-23：紀錄的搜尋、對話裡找、⌘F 的 E2E 通過（`agent-chats-4-search.spec`、`agent-chats-5-find.spec`）；缺：封存的對話在紀錄的搜尋裡照樣找得到、標「已封存」的 E2E（⌘K 用標題找得到已由 `shell-2-palette.spec` 驗過），封存通知裡「搜尋還找得到」那句也沒有驗。 2026-11-27 核對：缺的已驗，封存的對話在紀錄的搜尋照樣找得到，卡片標「已封存」，封存通知寫搜尋還找得到（`agent-chats-4-search.spec`）。o71 通過。
  - [x] 閱讀器 ⋯ 的「匯出 ▸」：要先有匯出單段對話的命令。 E2E 通過：Markdown、HTML、JSON Lines、原始檔、停止匯出（`agent-chats-7-actions.spec`；o16 Linux，2026-11-23）。
  - [ ] 「在 Finder 顯示」要選中檔案，不只打開資料夾：後端加 reveal（macOS `open -R`、Windows `explorer /select,`、Linux FileManager1 `ShowItems`）。 o16 Linux，2026-11-23：畫面送出帶檔案路徑的 `reveal_file`（`agent-chats-7-actions.spec`）；那個測試在傳輸層就回答，後端真的叫檔案管理員選中檔案沒有 E2E，留給 macOS 那一輪看。
  - [x] 「繼續對話」的接續指令：逐一確認各工具版本的指令（agent-history.md §9），之前只能複製工作階段 ID。 o16 Linux，2026-11-23：Claude Code CLI 確認過的版本複製接續指令、Claude 桌面版與 Codex 桌面版只複製工作階段 ID，E2E 通過（`agent-chats-7-actions.spec`）；缺 Codex CLI 確認過的版本（`CODEX_HOME=…`）的 E2E。 2026-11-27 核對：缺的已驗，Codex CLI 確認過的版本複製 `cd … && CODEX_HOME=… codex resume …`（`agent-chats-7-actions.spec`）。o71 通過。
  - [x] 專案頁做好後：標頭和資訊面板的專案連到專案頁；篩選的專案清單改用列專案的命令（現在全部封存的專案會漏掉）。 o16 Linux，2026-11-23：標頭的專案連到專案頁、篩選的專案清單列出全部專案，E2E 通過（`agent-chats-2-reader.spec`、`agent-chats-1-list.spec`）；缺資訊面板的專案連到專案頁的 E2E。 2026-11-27 核對：缺的已驗，資訊面板的專案打開專案頁、上一頁回來（`agent-chats-2-reader.spec`）。o71 通過。
  - [x] 側欄在全頁閱讀器時，「紀錄」也要設 `aria-current`（現在只有外觀亮起）。 E2E 通過（`agent-chats-2-reader.spec`；o16 Linux，2026-11-23）。
  - 只記錄、不修：清單的 `viewToken` 沒用來判斷過期；讀到一半發布換了，舊的視窗留給快取回收；專案下拉要先讀完全部才會顯示「沒有這個專案」；有「復原」的通知只停 4 秒；提示的語氣由前端依代碼決定。
- [x] Agent 對話的 AI 存取（agent-history.md §7「AI 存取」三個開關）：助理回答時引用 Agent 對話、對話的語意搜尋索引、MCP 讀 Agent 對話。後端已接入三項各自的權限、可定位到記錄的引用、可暫停與取消的語意索引工作及讀取審計；設定頁、Ask 引用與紀錄的搜尋模式已合併。後端另提供語意結果續頁、索引釋放預覽與確認、退出時的工作種類和拒絕原因，待畫面接入並以 E2E 驗證。[命令與權限](../architecture/desktop-command-surface.md#agent-conversation-ai-access)。 o16 Linux，2026-11-23：Ask 引用對話、對話的語意索引與搜尋（含續頁與拒絕原因）、索引建置的暫停繼續取消、關掉後索引釋放的預覽與確認，E2E 通過（`agent-ai-1-semantic.spec`、`agent-ai-2-ask.spec`、`agent-ai-3-index-tasks.spec`；這是對話的索引，和瀏覽紀錄的 `semantic-free.spec` 無關）；缺：MCP 讀 Agent 對話（`agent-chats-8-settings.spec` 只驗開關存得下來）、索引建置中結束 app 時詢問的 E2E。 2026-11-27 核對：缺的兩項已驗，MCP 讀一段對話拿到全部（含工具的輸入輸出）、搜尋找得到你說的與 shell 指令，設定關掉後同一個 app 讀不到也搜不到、再打開又可以（`agent-chats-9-search-scope.spec`）；索引建置中結束 app 先問並列出建置，留著 app 照常（`agent-ai-3-index-tasks.spec`）。o71 通過。
- [x] 背景任務做成 dashboard（`WORK-BACKGROUND-DASHBOARD`）：設計原型裡的背景任務頁（`#/tasks`），設定裡的工作清單搬過去，設定只留排程與限制。是上面兩塊的一部分，單獨列出來免得漏。 E2E 通過（`shell-1-tasks.spec`、`shell-5-ledger-tasks.spec`、`spaces-shell-tasks.spec`、`agent-ai-3-index-tasks.spec`；o16 Linux，2026-11-23）。
- [ ] 刪掉原型資料夾（`WORK-PROTOTYPE-2026-10-REMOVE`）。

### 5. 保護資料與能退回

Group 5 後端交接（2026-11-20，`track/group5`）。匯入撤回、拒絕與復原、降版交接、跨磁碟限制和儲存空間的指令與欄位見 [desktop-command-surface](../architecture/desktop-command-surface.md#group-5-archive-recovery-commands)。畫面接好且使用者流程通過 E2E 再勾選。新增的極端情況列在 BACKLOG 的「Group 5 — Recorded, not handled」。

- [x] 匯入搬家檔時保留這台的對話，匯錯可以撤回（`WORK-IMPORT-KEEPS-CONVERSATIONS`）。 E2E 通過：匯入前講明、兩邊的對話都留、儲存空間裡撤回與還原時勾選撤回都只移到垃圾桶（`import-keeps-conversations.spec`、`agent-view-only.spec`；o16 Linux，2026-11-23）。
- [x] 從安全副本修復對話（`WORK-AH-REPAIR-FROM-COPY`）。包含 2026-11-18 補上的兩件：對話讀不了的期間安全副本與還原照樣能做（現在會拒絕）；沒有可用副本時把壞掉的對話資料收成副本、從空的重新開始。 o16 Linux，2026-11-23：從副本修復、壞掉期間照樣做安全副本、從還驗得過的重新開始並把換下的收成副本，E2E 通過（`repair-1-rebuild.spec`、`repair-2-from-copy.spec`、`repair-3-start-fresh.spec`、`repair-4-access-denied.spec`）；缺：對話讀不了的期間真的做一次還原的 E2E（`repair-2-from-copy.spec` 只在修好之後打開還原對話框看說明）。 2026-11-27 補齊：對話讀不了的期間真的做一次還原，瀏覽紀錄回來、壞掉的對話原樣留著等修復、換下的收成副本（`repair-2-from-copy.spec`）。完整檢查通過（o86 Linux，2026-11-28：格式、lint、翻譯、型別、單元、建置、全部 Rust 測試；最後一個 E2E 測試修好後 o87 重跑格式、lint、型別、建置與全部 E2E，303 過、1 略過）。
- [x] 存檔打不開時的拒絕畫面（`WORK-ARCHIVE-REFUSAL-SCREEN`）。 o16 Linux，2026-11-23：較新版本讀不了與改不了、設定檔不見時重建、0.5 的存檔少了 Ask 對話檔時建空的、0.5 沒做完的刪除要打 DELETE 才做完，E2E 通過（`archive-refusal.spec`）；缺：在這個畫面上真的從安全副本還原（含輸入目前密碼那一步）、安裝或刪除紀錄對不上（`archive-control-invalid`）的畫面的 E2E；「立即檢查」更新只驗了按鈕在（開發版沒有更新器）。 2026-11-25 補了在畫面上從安全副本還原（含先打錯一次目前的密碼）與無法重播的安裝紀錄（`archive-refusal.spec`）。2026-11-27：寫 E2E 時讀程式找到的三件都修了（還原後 App Lock 留著、細節寫出要移走的紀錄、文案改成移走後重新啟動），E2E 驗還原後 App Lock 仍開著、重啟先出現鎖定畫面。完整檢查通過（o86 Linux，2026-11-28：格式、lint、翻譯、型別、單元、建置、全部 Rust 測試；最後一個 E2E 測試修好後 o87 重跑格式、lint、型別、建置與全部 E2E，303 過、1 略過）。「立即檢查」更新在開發版沒有更新器，發布前在打包好的 app 上確認（第 7 組）。
- [x] 把存檔轉回 v0.5.0 能開的樣子（`WORK-UPGRADE-ROLLBACK`）。 o16 Linux，2026-11-23：準備、下次啟動先問、密碼錯拒絕、收回後造訪與對話都在、帶走的副本照樣列出，E2E 通過（`rollback-v05.spec`）；E2E 裡沒有 0.5.0 的執行檔，0.5.0 真的打開準備好的存檔只有 Rust 測試；再開時選「不帶回對話」只驗了選項在畫面上。 2026-11-27 補齊：再開時選「不帶回對話」，存檔帶著所有造訪打開、沒有對話，放在旁邊的資料夾當下與重啟後都原封不動（`rollback-v05.spec`）。完整檢查通過（o86 Linux，2026-11-28：格式、lint、翻譯、型別、單元、建置、全部 Rust 測試；最後一個 E2E 測試修好後 o87 重跑格式、lint、型別、建置與全部 E2E，303 過、1 略過）。0.5.0 執行檔真的打開準備好的存檔，照舊由 Rust 測試與 2026-11-16 用發布的 `.deb` 跑的那次證明。
- [x] `raw-snapshots/` 連到別的磁碟（`WORK-LINKED-SNAPSHOTS-FOLDER`）。 o16 Linux，2026-11-23：匯入在檢查時就拒絕、什麼都沒動，E2E 通過（`import-keeps-conversations.spec`）；缺：還原與切換加密遇到同樣的連結的 E2E。 2026-11-25 補齊：從安全副本還原與關掉加密遇到同樣的連結，都在檢查時停下、什麼都沒動（`import-keeps-conversations.spec`）。完整檢查通過（o86 Linux，2026-11-28：格式、lint、翻譯、型別、單元、建置、全部 Rust 測試；最後一個 E2E 測試修好後 o87 重跑格式、lint、型別、建置與全部 E2E，303 過、1 略過）。
- [x] Windows 上模型換檔（`WORK-WINDOWS-MODEL-REPLACE`）。 2026-11-27 核對：v0.6.0 的內建模型與 v0.5.0 相同（同一個 repo，三個檔案的 SHA-256 一樣），升上來的 Windows 使用者不會換檔，v0.6.0 碰不到；改成只記錄，哪一版換了模型的釘選，那一版發布前先修（見 BACKLOG）。
- [x] 搬家丟掉使用者改過的網站分類與搜尋引擎規則、已存網頁文字搬過去找不到，以及 `WORK-VAULT-FOLLOWUPS-2026-11` 其餘各項。 2026-11-27：後端第 5 組做了（搬家檔格式 3 帶網站分類、搜尋引擎規則與網頁正文的對應，儲存空間算進其餘資料夾，「刪除所有資料」認得根目錄的舊搬家檔），E2E 驗網站分類跟著檔案過去（`move.spec`）。完整檢查通過（o86 Linux，2026-11-28：格式、lint、翻譯、型別、單元、建置、全部 Rust 測試；最後一個 E2E 測試修好後 o87 重跑格式、lint、型別、建置與全部 E2E，303 過、1 略過）。還原時設定跟著副本回來（`archive-compatibility.md` 已定）；Ask 對話：還原時留這台電腦現在的，搬家匯入時留這台的、加上檔案的（Claude 2026-11-27 定並做了；不然用匯入前的副本撤回匯入時，這台原本的 Ask 對話拿不回來。Rust 測試在 Linux 上跑過，匯入的 E2E 在 o87 通過）。 沒做的三項照規則只記錄，留在 BACKLOG 的 `WORK-VAULT-FOLLOWUPS-2026-11`：各操作對資料庫伴隨檔的處理、安裝與刪除所有資料在當機時的邊界、快照記下含哪幾種資料。
- [x] 存檔的不變量測試（`WORK-ARCHIVE-INVARIANTS`）。 2026-11-27：照 BACKLOG 先做的那幾條都有了。存檔資料夾裡沒有不認得的檔案（`WORK-VAULT-STORE-ROLES` 做的）；使用者輸入的東西經過每種操作都還在，含刪除後什麼都不剩、打開 0.5.0 的存檔（`vault_lifecycle::support::person_entered`，Codex 寫，Claude 剪過；新加的表或設定欄位沒分類就失敗）。它抓到搬家檔匯入已有對話的存檔會丟掉專案的命名、分區與釘選，已修（Codex 寫）。加密模式下沒有明文那一條要等 `WORK-ENCRYPT-AT-REST-ALL`（用戶 2026-11-18：不在 v0.6.0）；其餘幾條留在 BACKLOG。Rust 測試 2026-11-27 在 Linux 上跑過（只跑相關的）；E2E 等全部做完後的完整檢查。
- [x] `WORK-WIPE-UNDONE-NOTICE`、`WORK-FAT-DATA-FOLDER-NOTICE`、`WORK-FAT-TWO-NAMES-EXPORT-SWEEP`、`WORK-MOVE-FILE-APP-VERSION`、`WORK-WRITE-LOCK-WINDOWS`、`WORK-WIPE-WAITS-FOR-BACKUP`。 o16 Linux，2026-11-23：`WORK-WIPE-UNDONE-NOTICE`（`wipe-notice.spec`）與 `WORK-MOVE-FILE-APP-VERSION`（`import-keeps-conversations.spec`、`upgrade-v05.spec`）E2E 通過；`WORK-FAT-DATA-FOLDER-NOTICE` 只驗了不在 FAT 上時不出現；其餘三項沒有 E2E。 2026-11-27 核對：其餘也都做了，沒有自己畫面的用 Rust 測試證明。`WORK-WIPE-WAITS-FOR-BACKUP`：刪除等正在跑的備份做完（`vault_lifecycle::group5::a_wipe_waits_for_an_admitted_browser_backup`）；`WORK-FAT-TWO-NAMES-EXPORT-SWEEP`：匯出資料夾清暫存檔時，內容和旁邊某個檔案一樣的留著（`group5::export_cleanup_keeps_equal_sibling_bytes_even_under_another_filename`）；`WORK-FAT-DATA-FOLDER-NOTICE` 照建議只提醒不擋，偵測在真的 FAT32 與 exFAT 映像上驗過（`storage_volume`，要掛載磁碟，手動選跑）；`WORK-WRITE-LOCK-WINDOWS`：說明改成現況（`write_lock.rs`、`data-model.md`）。

### 5b. 備份的深度審查與兩個新工具（用戶 2026-12-01）

- [x] **WORK-BACKUP-REVIEW-1201** — 跨平台備份的深度審查：瀏覽器與 Agent 對話，查錯誤假設、資料遺失、「說成功其實沒成功」。
  - 審查由 Codex（GPT-6.2 Astra max，唯讀）做，查了瀏覽器原始碼與這台電腦的真實資料（只看結構與數量）。每一條由獨立的 Opus 讀者對過程式碼，Claude 判定，再和審查方討論三輪，定下長期最好的修法；過度設計的部分（給舊版存檔的後備、反向交接的對照表、跨區塊的暫存計數器等）在第三輪刪掉，審查方同意。
  - 瀏覽器 14 項，要修 13 項（B07 只改文件）。最重的：Takeout 同一毫秒內同網址同標題的第二筆被當成重複丟掉（B01，真實匯出約 50 萬筆中 5 筆）；Linux 上 Flatpak 與原生 Chrome 同名設定檔共用一個鍵（B02）；新分頁開的連結在洞察裡算成直接輸入（B03，Claude 決定改算連結，洞察重建一次）。
  - Agent 14 項，要修 11 項；AG-14 已隨加速修好，AG-04、AG-11 只記錄。最重的：Windows 上從 Microsoft Store 裝的 Claude 桌面版找不到（AG-02）；Windows 上路徑大小寫與 `\\?\` 前綴讓附件和另外核准的資料夾讀不到（AG-03）；檔案還在寫入時，通知卻說全部存好了（AG-01：維持「留到下次」的既有設計，只改說法並補一次重試）；排程同時備份兩種資料時，一種的警告被另一種的成功蓋掉，沒有視窗時 Agent 備份還可能被中途關掉（AG-13 與 B13）。
  - 定案的修法在交接資料夾 `review-1201/{BROWSER-FIXES,AGENT-FIXES,TRIAGE}.md`。修正由 Codex 分兩條實作，每項先寫會紅的測試。
  - 已合併（後端與 UI 各一個提交）。獨立的 Opus 審查各擋下幾個問題，退回 Codex 修好後才合併：瀏覽器那邊是任何一個設定檔有問題就跳全域警告、Takeout 匯入把每筆造訪留在記憶體、一個沒釘住索引的查詢；Agent 那邊是背景重讀讓 Antigravity 每次開啟都重讀不收斂、還原錯誤匯入時可能把本機接著寫的對話丟進垃圾桶、目錄預處理丟掉「留到下次」、系統列警告不會消失。UI 與三種語言的文字由 Opus 子代理與 Claude 做。
  - 完整 gate 第一次跑出的問題（2026-12-01，都先重現、修正前的測試是紅的）：
    - Takeout 的同一時間雙胞胎編號只在檔案由新到舊排列時成立；三份真實匯出都是這樣排的，但 E2E 夾具是由舊到新。夾具改成由新到舊，另外在檔案順序不對時加一則說明（`takeout-out-of-order`），不讓少算的造訪悄悄消失。
    - 瀏覽器直接匯入用本機設定檔的鍵時，綁定的是設定檔裡的 History 檔、不是資料夾；之後的探索把本機設定檔改名成 `chrome:native/Default`，已選的設定檔變成「找不到」，排程備份一直是部分完成。現在綁定在資料夾裡面也算同一個設定檔。
    - Agent：手動重新解析在發布後被停止，證據庫停在舊的對話 ID，搬入紀錄的復原失效且永遠不會修好（GPT 找到）。手動重新解析發布後一定先記好新 ID；備份中途停止或當機的，下次開啟時由背景維護補上。補上之前，讀取與證據兩邊說法不一致的對話，復原搬入在預覽和執行時都先不動它（否則合併時較早的搬入紀錄會把合併後的對話移到垃圾桶；用戶 2026-12-01 轉來的提醒，照「不出意外」補上）。GPT 另寫的「復原前模擬轉移」重複了一般的轉移流程，沒收。
    - Start Fresh 或搬家之後從備份頁「Choose folders…」開始的存檔，對話框存完就自己關掉，看不到結果（Antigravity 的 E2E 抓到）。
    - 其餘是測試本身：工具資料夾清單少了 Antigravity 與 Devin、開啟檔案數測試在背景合併索引時取樣、dev bridge 的 JSON 範例、兩支 E2E 的定位與起始狀態；`minimatch` 的新安全公告（升到 11.0.10，原本的版本覆寫不再需要，拿掉）。
  - 完整 gate 通過（2026-12-02 boxd Linux）：Rust 最後一次改動後的完整 Rust、兩種 clippy、dev bridge、release 設定檢查；之後只改了前端與測試，JS 檢查（格式、lint、翻譯、型別、單元、稽核）在本機、建置與 E2E 在 gate：E2E 311 過、1 略過（Linux 不安裝排程），備份完整性 10 + 1。
  - Windows 與 macOS 的 Platform Native 通過（2026-12-03，GitHub Actions）。boxd 的 gate 只有 Linux，只給 Windows 或 macOS 的程式要在這裡才編得到、跑得到（審查的 AG-02、AG-03 等）。Windows：完整 Rust 測試加 release 建置的 lint；macOS：Rust 測試、release lint 與完整 E2E（308 過、4 略過，備份完整性 10 + 1）。Windows 第一輪抓到：
    - Pi、Devin 與 Microsoft Store 版 Claude 的資料夾以 `/` 串接，Windows 上顯示成 `C:\Users\名字\.pi/agent`。改成逐段組起來，顯示 Windows 自己的分隔符號（Agent 對話還沒發布，沒有已存的選擇依賴舊寫法）。
    - 其餘三個是測試本身：GitHub 的 Windows 機器上暫存資料夾用 8.3 短檔名（`RUNNER~1`），兩個測試用這個寫法當已選資料夾或附件路徑，和 app 存的正規路徑對不上；另一個用「資料夾佔住紀錄的位置」讓保存失敗，但 Windows 把這種錯誤當成檔案被別的程式佔用、等一下再試，測試 100 毫秒後就把紀錄放回去，保存反而成功。附件路徑用短檔名指向已選資料夾時算成「在你選的資料夾外」，記進 BACKLOG（`WORK-AH-WIN-SHORT-NAMES`）。
    - dev 版從最新提交重建為 `app-1203c`（取代 `app-1202`），等用戶驗收。
    - 用戶 2026-12-02 起回報的（細節見 CHANGELOG 2026-12-02、2026-12-03）：
      - [x] Agent 備份沒有一次正常完成：已經不在的附件被算成沒存下，整次備份變成部分完成。改記在引用它的對話的備註；真實 Codex 資料夾的副本上跑完是完整。
      - [x] Codex 是開源的，為什麼它的對話還有備註：照 Codex 的原始碼讀新的記錄類型、它給每個內容項目標的種類、貼圖訊息的兩份副本。真實副本上看不懂的記錄 41 → 13（11 則是舊版 Codex Desktop 只留下送給模型那份的貼圖提問，證明不了是你送出的，還藏著：Codex 自己的畫面也不顯示它們，最可能是退回過的那幾輪，2 則是 Codex 自己標成 `unknown` 的文字），附件備註 189 → 139（貼圖從對話檔裡的圖片畫；剩下的是 Codex 在 `exec` 裡看過的圖片，記錄裡沒有東西把它們綁到某一張輸出的圖片）。
      - [ ] Agent 備份太慢（碼錶量到每 100 MB 約 48 秒）：檢查點、每檔工作數、成員查詢、沒變的檔案不再重讀，都已合併（`WORK-AH-BACKUP-SPEED`）；下一次真實備份要看摘要行與那條 369 秒的 UPDATE。
- [x] **WORK-AH-ANTIGRAVITY** — 備份與閱讀 Google Antigravity 的 Agent 對話（用戶同意用這台電腦的真實資料開發與測試）。
  - App、IDE、CLI 三個資料夾與 IDE 的搬家副本，一段對話一個 cascade ID；本體是每段對話的 SQLite（步驟是 protobuf），從存檔裡保留的內容讀，工具資料夾刪掉也讀得到。真實資料：176 段、127 份可讀本體共 10,054 步、49 份工具自己加密的舊本體（只存原樣，顯示標題與日期並說明原因，不找金鑰）。
  - Codex 寫後端；Opus 審查找到四個要擋的問題（一個壞檔讓整次備份所有工具都停、文字格式的步驟讓建頁失敗、私自略過 `node_modules` 等檔案、前端型別），修好後已合併。Claude 做工具清單、圖示、三種語言的文字、加密的說明，以及 E2E（`agent-antigravity.spec.ts`：工具後來才出現、開啟要先看資料夾、備份、閱讀、加密那段的說明、刪掉資料夾後再備份照樣讀得到）。
  - 之後補上：預覽清點與每次備份的專案資料夾檢查各有一份自己的工具清單，都漏了 Antigravity（開啟時的「先看資料夾」會失敗）；改成同一份 `Harness::DESKTOP`，並用測試釘住它與設定的工具清單相同。
  - E2E 通過（`agent-antigravity.spec.ts`；2026-12-02 boxd Linux）。這支接在 repair 的 Start Fresh 之後，那時要先在備份頁重新選資料夾；從那裡開始的存檔原本存完就關掉對話框、看不到結果，一起修了（CHANGELOG 2026-12-02）。
- [x] **WORK-AH-DEVIN** — 備份與閱讀 Devin（CLI 與桌面版共用的本機對話庫）。
  - 研究完成：`~/.local/share/devin/cli/sessions.db` 是唯一來源；桌面版的回放快取、雲端對話、舊的 Windsurf/Cascade（加密）不在範圍。每段對話一個來源，一次唯讀交易匯出；匯出時每張表結束就收一個區塊，真實的 16 次寫入新增的壓縮資料從 110.8 MB 降到 4.6 MB。資料庫檔與 WAL 都沒變就整個跳過。
  - Codex 寫後端（四輪）。真實資料：12 段對話、10,466 個節點、114 個根、4 個子代理分支、654 張內嵌圖片全對上；約 900 MB 的對話庫首次備份 12.7 秒，新增一個節點後 10.1 秒（唯讀交易開 2.1 秒），沒變時 30 毫秒、不打開資料庫。
  - Opus 審查擋下兩個問題（Claude 親自核對過）：讀取交易中開關同一個資料庫檔會讓 SQLite 的鎖失效（Devin 結束時可能讀到不一致的內容）；共用匯出把每張表算兩次（Codex 狀態庫和每個 Antigravity 本體升級後各多一個假版本）。其餘：會話內的子代理改成「開在父對話的某個分支」（不另造對話 ID），檔案修改改成真正的差異，摘要的快取刪掉。
  - 移植到 Agent 修正後的擷取結構後合併；前端（圖示、名稱、工具清單、說明文字、子代理卡片）由 Opus 子代理與 Claude 做。E2E 通過（`agent-devin.spec.ts`：工具後來才出現、先看資料夾、備份兩段對話、閱讀主線與檔案修改、會話內的子代理在側邊面板、刪掉資料夾後照樣讀得到；2026-12-02 boxd Linux）。

### 6. 其他分支留下、還沒做的，與 BACKLOG 其餘每一項

2026-11-22 逐項分了類（95 項；分類表與每項的證據在交接資料夾 `merge-1118/group6-triage.md`）：正常使用會碰到、要修的 3 項，已經修好的 16 項，只記錄的 75 項，要用戶決定的 1 項。

- 要修：毛玻璃幾乎看不出來（2026-11-22 修了，桌面視窗上的樣子在發布前 macOS 那一輪看）；排程備份跑完，開著的視窗不知道，「上次備份」停在舊的時間、過了兩倍間隔圓點變色（2026-11-22 修了並合併，E2E 先紅後綠）；KDE Plasma 的 Wayland 上有兩條標題列（`WORK-WAYLAND-UNDECORATED`，2026-11-27 在 KWin 上重現並修好，見 BACKLOG）。
- 要用戶決定：`WORK-SEMANTIC-INDEX-CLEAR-ENTRY`，關掉語意搜尋後索引留在磁碟上（14.4M 造訪時 4–59 GB），app 裡沒有刪它的地方；要不要加回來、放在哪裡。 用戶 2026-11-22 要回來，畫面已做（見 CHANGELOG 同日）；E2E 通過：設定 › AI 的「釋放…」、「釋放空間」裡勾選索引、切換模型時寫出索引大小，釋放的大小等於畫面上寫的，確認框講明造訪與全文搜尋會留著（`semantic-free.spec` 3/3；o18 Linux，2026-11-23）。釋放後造訪與全文搜尋照常，只有 Rust 測試驗過，E2E 沒有。
- 其餘只記錄，留在 BACKLOG，v0.6.0 不做。下面兩段是分類前的清單，留著方便對照，不是待做的工作（2026-11-27：要修的 3 項與要用戶決定的 1 項都做完了）。

合併進來的分支自己記下的：

- `WORK-SEMANTIC-FOLLOWUP-AUDIT`（semantic 分支）：八條可疑項逐條用正常操作重現、定根因、定方案再修：同一造訪換內容後映射不換 key（即 `WORK-SEMANTIC-REMAP-CHANGED-CONTENT`）、外部備份後畫面用舊 snapshot、延遲的 snapshot 蓋掉新設定（即 `WORK-SNAPSHOT-WRITE-ORDER`）、還原後來源與資料庫年代不一致、還原後 generation 撞名、手動更新全量核對（即 `WORK-INDEX-UPDATE-WALKS-ARCHIVE`）、大型查找快取寫入時程序中止。
- window-controls 分支：`WORK-SCHEMA-UPDATE-SCREEN-EARLY`、`WORK-ONBOARDING-QUIT-MIDWAY`、`WORK-WAYLAND-UNDECORATED`（KDE）、`WORK-STATUS-SCREEN-OVERFLOW`、`WORK-E2E-WINDOW-FRAME-DEFAULT`、`WORK-NATIVE-WINDOW-CHECK`、`WORK-WINDOW-INACTIVE-LOOK`、`WORK-UI-SMALL-FINDINGS-2026-11-14`、`WORK-E2E-SEARCH-TOPIC-BY-NOW`（那個 spec 在這條分支已改成不靠時間；剩下掃其他 spec 有沒有同樣寫法）。 `WORK-WAYLAND-UNDECORATED` 2026-11-27 做完；其餘照 2026-11-22 的分類只記錄。

BACKLOG 原有的，依領域：

- 讀取與回應：`WORK-INSIGHTS-COLD-READS`、`WORK-UNBOUNDED-READS`、`WORK-SLOW-READ-ALARM`、`WORK-STALE-WHEN-BACKEND-SILENT`、`WORK-EMPTY-WRITE-CHECKPOINT`、`WORK-TURSO-MINMAX-WRAPPER-AUDIT`、`WORK-TURSO-COMPOSITE-KEY-PLANS`、`WORK-RECLASSIFY-STALL`、`WORK-SCALE-BENCH-RERUN`。
- 備份與匯入：`WORK-STAGING-BUSY-WAIT`、`WORK-URL-TITLE-REFRESH`、`WORK-WINDOWS-RAW-COPY-CHECK`、`WORK-SAME-VISIT-UNDONE-STAND-IN`、`WORK-INSIGHTS-LATE-OPENERS`。
- 語意索引：`WORK-SEMANTIC-INDEX-CLEAR-ENTRY`、`WORK-SEMANTIC-VISIT-SIDECAR`、`WORK-INDEX-SEARCH-WHILE-BUILDING`、`WORK-INDEX-ROW-CLEANUP-OFF-JOB`、`WORK-INDEX-RESOLVE-RETRY-LIMIT`、`WORK-INTELLIGENCE-MIGRATION-OPEN`。 `WORK-SEMANTIC-INDEX-CLEAR-ENTRY` 已做、E2E 通過（見上面「要用戶決定」那一條）；剛建完索引約一秒內「釋放」會說有工作在跑，記在 `WORK-SEMANTIC-FREE-BUSY-AFTER-BUILD`。
- 搜尋：`WORK-SEARCH-OR-OPERATORS`、`WORK-SEARCH-ACCENT-GRAMS`、`WORK-SEARCH-TYPO-WALK`、`WORK-SEARCH-QUOTED-LITERALS`、`WORK-SEARCH-NEAR-DUPLICATES`、`WORK-SEARCH-FAMILY-ACROSS-PROFILES`、`WORK-HISTORY-SEARCH-NOTES-E2E`、`WORK-INSIGHTS-TITLE-QUERY`。
- 介面與行為：`WORK-QUIT-FOLLOWUPS`、`WORK-TAG-SAVE-FAILURE-STALE`、`WORK-PERF-OG-QUEUE-A`。
- AI：`WORK-AI-MAPREDUCE-A`、`WORK-AI-CTX-BUDGET-A`、`WORK-TEST-REAL-IO-A`。
- 2026-11-18 各份回報順帶發現的：`WORK-SEMANTIC-FINGERPRINT-WEIGHTS`、`WORK-MODEL-DOWNLOAD-CANCEL-FLAG`、`WORK-AH-LIBRARY-FINDINGS-2026-11-18`。
- 依賴與測試：`WORK-DEPS-LATEST`、`WORK-SCRAPER-LATEST`、`WORK-SQLCIPHER-SQLITE-354`、`WORK-FLAKY-BLOCK-CACHE-RSS`（與 `WORK-FLAKY-CACHE-RSS-TEST` 是同一個測試）、`WORK-COMMAND-CONTRACT-PARITY`、`WORK-DOCS-DRIFT-2026-11`、`WORK-REVIEW-0612-FOLLOWUPS-A`、`WORK-V05-SIDE-FINDINGS-2026-11`。

不在 v0.6.0 的（用戶 2026-11-18 逐項確認）：`WORK-AH-PERMANENT-DELETE`（永久刪除單段對話）、`WORK-AH-MORE-TOOLS`（Continue、Cline、Roo Code）、`WORK-AH-BULK-ACTIONS`（一次封存或刪除多段對話）無限期擱置；`WORK-ENCRYPT-AT-REST-ALL`（加密模式下網頁文字與瀏覽器檔案副本也加密）繼續擱置。除了這四項，沒有別的延後。

被擋住的，各缺什麼（輪到時向用戶要）：

- [!] `WORK-RELEASE-SIGNING-A`：要 Apple Developer 帳號與用戶授權。
- [!] `WORK-WINDOWS-SNAP-LAYOUTS`、真的 Windows 電腦上的實測：要一台 Windows 11。
- [!] `WORK-VECTOR-MEMORY-AT-SCALE`：等用戶在研究文件的 A / B / C 中選。
- [!] `WORK-DECISION-MODELS`、`WORK-SEED-TURSO-ASSERT`：要磁碟空間（後者約 40 GB）。
- [!] `WORK-REKEY-STALL`：等重現。

### 7. 發布

- [x] 全部工作做完後，照 BACKLOG 的 `WORK-V060-REVIEW-BLOCKS` 分範圍審查（用戶 2026-11-20：做完一塊就審查一次的做法取消，之後的審查全部等到最後）。 2026-11-27 審完四塊，修了五項，其餘記在 BACKLOG；之後又修了兩項（存好的 AI 金鑰只送到它存的那台伺服器；從 0.5.0 回來選「不拿回來」時說清楚 Agent 備份會停），見 CHANGELOG。完整檢查通過（o86 Linux，2026-11-28：格式、lint、翻譯、型別、單元、建置、全部 Rust 測試；最後一個 E2E 測試修好後 o87 重跑格式、lint、型別、建置與全部 E2E，303 過、1 略過）。
- [ ] landing page：補 Agent 空間的介紹、圖片，重錄 demo 加上 Agent 空間（`WORK-SITE-DEMO-V060`），網站的檢查進 CI，合併 PR #25；Cloudflare Pages 與網域要用用戶的帳號。 2026-11-28：網站的檢查進了 CI（`feat/landing-page` 上的 `site.yml`：Linux 跑型別、建置、Chrome 的頁面檢查與 demo，macOS 跑 WebKit；還沒在 GitHub 上跑過），中文改寫子代理。順序（Claude 定）：發布流程從一個定下來的 commit 建草稿（v0.5.0 是 `release/candidate-v0.5.0` 上的 commit，tag 指著它），demo 就在草稿階段從那個 commit 在 Mac 上重錄、重拍 Agent 畫面（跟發布前 macOS 那一輪 E2E 用同一份 debug 建置），公開發布時合併 PR #25，官網和 app 同時上線。demo 的「關於」寫版本和 commit，候選分支合併時會 squash，所以要用發布用的那個 commit，它在 tag 上找得到。錄音的程式 2026-11-28 寫好（Opus 寫，Claude 讀了擋真實對話的檢查），在 gate 上試錄、三種語言的 demo 檢查都過，提交在 `feat/landing-page` 的本機，跟 Mac 上的錄音一起推（細節在那條分支的 BACKLOG `WORK-SITE-DEMO-V060`）。還要用戶的：Cloudflare Pages 與網域。
- [ ] 在 macOS 上完整跑一次 E2E（用戶 2026-11-18：至少一次，放在最後，開發過程中不在這台電腦上跑）。同一輪在桌面視窗上看毛玻璃的深淺兩種主題（2026-11-22 修了毛玻璃幾乎看不出來，E2E 的頁面不是桌面視窗，選不到毛玻璃）。Linux 的 gate 看不到只在 macOS 才有的行為（鑰匙圈、排程、檔案系統）。更正（2026-11-18）：之前寫「Platform Native 只跑 Rust 測試」是錯的，它的 macOS 工作在 GitHub 的 macOS 機器上跑整套 E2E（`bun run test:e2e`），每次觸發都跑；2026-11-18 那次就抓到一個只在慢機器上出現的 spec 等待寫法（`semantic-progress.spec.ts`，已修，等下一次 macOS 執行證實）。所以 macOS 的 E2E 平常由 Platform Native 看，用戶電腦上的這一次是發布前在真的鑰匙圈與排程上的最後確認。先做完 `WORK-E2E-WINDOW-OFF-THE-DESKTOP`。 用戶 2026-11-28 決定現在就跑（「現在就跑（建議）」）；驗收如果改了程式，再跑一次。 2026-11-29 第七輪全過（`1a056a80b`，用戶的 Mac）：300 過、4 略過（一個只在 Linux 跑，三個要第二顆磁碟），備份完整性兩組 10 + 1 過，沒有缺翻譯；之後的 commit 只動文件和 Rust 測試的準備程式。前六輪各停在一個測試上，都是測試等待的寫法，產品程式動過的只有任務列表的進度（見 CHANGELOG）。證據在交接資料夾 `macos-e2e-1128/`（`run-7-passed.log`、`run-7-artifacts/`）。還沒做：桌面視窗上看毛玻璃的深淺兩種主題，放進用戶驗收 app 的那一輪。
- [ ] 發布流程實跑一次（`WORK-RELEASE-REHEARSAL-V06`，動 GitHub 前問用戶）。 2026-11-28 重建驗收 app 時才發現 release 版編不過（已修）：那時 CI 和完整檢查只編 debug 版。現在 `check:rust` 也跑 release 版的 clippy（`lint:rust:release`，CI 跟著跑），Platform Native 在 macOS 與 Windows 上各跑一次，各平台自己的程式碼也編到。之後 macOS 的 release 版完整編過；Linux 在 gate 上用 `cargo check --release --workspace` 檢查過整個 workspace（o88，沒有警告），沒有完整建置。Windows 的 release 版要到這次預演才編得到。 用戶 2026-11-28 同意：把候選分支推上 GitHub、跑 Platform Native、跑一次 `prepare`（unsigned preview，草稿不公開）。跨版本測試 2026-11-28 搬進 repo（`scripts/cross-version/`，Opus 寫），在 gate 上對現在的程式跑過兩次都通過，舊版的行為跟 11-16、11-25 一樣；發布前在發布的 commit 上用這次的 `.deb` 再跑一次。 2026-11-28 預演兩輪（`rehearsal/v0.6.0-rc.1`，版本 `0.6.0-rc.1`，從不合併）：第一輪只有 Apple Silicon 建成，Linux（RPM 檢查誤判）、Intel Mac（映像卸載太快）、Windows（MSI 不收 `rc.1`）各修一處；第二輪四個平台全建成，9 個安裝包、`RELEASE-MANIFEST.json`、`SHA256SUMS.txt` 在不公開的草稿 `v0.6.0-rc.1` 裡，沒有發布。跨版本測試用預演的 `.deb` 在它的 commit 上跑過（gate 的 o93）：78 項全過，結果在交接資料夾 `c10/run-2026-11-29-rc1/`。Platform Native：Windows 通過（2026-11-29：平台檢查全過，正式版 clippy 修了一處只在 Windows 出現的警告後也過了）；macOS 那一份在 GitHub 的機器上有 13 個 Agent 測試失敗，本機 Mac 全過，記在 BACKLOG，不當綠燈。之後要問用戶：草稿 `v0.6.0-rc.1`、`v0.6.0-rc.2` 和兩條預演分支什麼時候刪。
- [ ] 在真的 Windows 電腦上（Defender、OneDrive）跑一次還原、匯入、刪除所有資料、Agent 對話備份。同一輪拔掉電源等一次排程，確認用電池時排程照樣跑（2026-11-27 改的，只在 Linux 上驗過產生的設定）。跑完再確認發布說明裡的兩句：「Windows 上 v0.5.0 的還原、搬家檔、切換加密失敗，這一版修好了」與「舊排程要按重新安裝」，現在只在 GitHub 的 Windows 機器上驗過。 用戶 2026-11-28：用 Devin 的雲端電腦（有 Windows、Mac、Linux），Claude 替每一台寫清楚的驗收指示；用電池時排程照樣跑那一項不驗（用戶 2026-11-28：「沒有 windows 筆電。拔電池這種事聽起來像是我們過度干涉和過度設計，不驗證。」）；雲端電腦多半也沒登入 OneDrive，測得到多少就寫多少。 2026-11-29 Devin 驗完 Windows 與 Linux 的 rc.1：修了五項（Linux 沒有鑰匙圈時的刪除、備份後的連結預覽、Windows 的主控台視窗、Windows 的專案合併、HTML 匯出畫得跟閱讀器一樣），其他記在 BACKLOG，見 CHANGELOG 同一天。完整 gate 通過、rc.2 預演建成（2026-11-29，不公開的草稿 `v0.6.0-rc.2`）；接下來請 Devin 照交接資料夾的 `devin/retest-rc2-windows.md`、`devin/retest-rc2-linux.md` 重驗受影響的步驟。 2026-11-30 Devin 重驗完 rc.2：rc.1 修的五項過了；新找到四項都修了（Windows 每次備份與解鎖閃出的主控台視窗、子代理卡片在有兩份來源時不見、放回對話時子代理沒跟著回來、Linux 縮放 200% 時視窗按鈕按在圖示上沒反應），見 CHANGELOG 同一天。完整 gate 通過（o112）。rc.3 預演：Windows、Linux、Apple Silicon 建成，放在不公開的草稿 `v0.6.0-rc.3`；Intel Mac 停在建置後的身分檢查（15 秒上限太緊，已改成兩分鐘，下一次預演驗證），所以草稿沒有 Intel Mac 的安裝包、也沒有雜湊清單；接下來請 Devin 照 `devin/retest-rc3-windows.md`、`devin/retest-rc3-linux.md` 重驗。Linux 8B.2 那個搬家檔還沒結論，要拿到檔案本身（2026-11-30 拿到並查過，見下）。 同一天 Devin 重驗完 rc.3：Windows 全過；Linux 按鈕與拖邊都過，頂端那一條離上緣 17 個螢幕像素雙擊不會最大化，已修。完整 gate 再跑一次通過（o113），rc.4 預演五個平台都建成（不公開的草稿 `v0.6.0-rc.4`，Intel Mac 也過了）；接下來請 Devin 照 `devin/retest-rc4-linux.md` 補驗雙擊、交出 8B.2 的搬家檔。 2026-11-30 Devin 驗完 rc.4：按鈕、拖邊、`Close` 過；頂端那一條離上緣 +14、+19 雙擊仍不會最大化（+21 會），修了一處（視窗本身也用 5 點的邊），KDE 測試機上沒有退步，但這台本來就重現不出來，要 Devin 用下一個預演版再驗。8B.2 的搬家檔：乙和約 5650 種打錯都打不開檔案的信封，rc.1 那次進到 PathKeep 的不是乙，沒找到 PathKeep 的問題；還差真視窗的鍵盤輸入沒驗，rc.5 裝到 KDE 時驗（CHANGELOG）。同日 macOS 的 Platform Native 第一次全綠（E2E 302 過）。rc.5 預演四個平台都建成（不公開的草稿 `v0.6.0-rc.5`）；KDE 測試機上雙擊和正式版的判斷記錄都對，8B.2 用真視窗打字驗完結案（CHANGELOG）。請 Devin 照 `devin/retest-rc5-linux.md` 驗雙擊（交接資料夾，`.deb` 在 `devin/files-rc5/linux/`）。候選分支的 Platform Native：Linux、Windows 過；macOS 停在 E2E 閒置上鎖的測試環境問題（已修 `lock.spec`，下一輪 macOS 重跑）。進行中：Agent 備份加速（`WORK-AH-BACKUP-SPEED`，Codex 照審過的計畫逐步做、每步實測）。用戶 2026-11-30：dev 版的資料都刪了（已刪）；`app-1130b` 先不測，等改完再建最新的給用戶。用戶 2026-11-30 決定：預演草稿 `v0.6.0-rc.1`–`rc.4` 和四條 `rehearsal/` 分支，等 v0.6.0 發布之後一起刪。
- [x] 發布說明：改了儲存格式後舊版打不開；從 v0.6.0 裝回 v0.5.0，v0.5.0 啟動時就結束、沒有說明。 2026-11-28 三種語言的草稿寫好：`docs/plan/releases/v0.6.0/notes.{en,zh-TW,zh-CN}.md`（Opus 照 CHANGELOG 與文件起草，Claude 對過來源、刪掉沒有依據的一句和舊的速度數字）。「升級之前」寫了舊版打不開、0.5.0 匯入不了這一版的搬家檔、怎麼退回 0.5.0、Windows 舊排程要重新安裝。後續兩件寫在下面兩項（真的 Windows 那一輪、發布）。
- [ ] 合併回 main、發布（要用戶明確同意）。發布時把供應鏈稽核的結果填進發布說明（`docs/plan/releases/v0.6.0/` 三個檔案裡留了位置）。

## CURRENT FOCUS

- [x] **WORK-VAULT-STORE-ROLES** — Agent 對話的資料庫併進 PathKeep 的存檔，並把「存檔裡有哪些資料庫和資料夾」集中到一張表（v0.6.0；2026-11-14 從 BACKLOG 搬上）（o16 Linux，2026-11-23：程式庫接上存檔、T12、T21 的 E2E 通過，已在第 2 組勾；其餘還開著。2026-11-25：T06、T13 核對後勾掉，T19 補上加密的存檔，CHANGELOG 寫了，這一塊完成。）
  - 進度（2026-11-14）：方案階段。GPT astra 讀完程式寫了方案，另有一份獨立寫的方案對比過，審過一輪後修訂。兩份的主要決定一致：Agent 對話用同一個 Store 的新角色（不是第二個 Store）、一張有型別而且編譯期就完整的表、自己的金鑰標籤、先把現在的行為釘住再重構。修訂後定下的：
    - 新資料庫在 v0.6 第一次打開存檔時就建空的（不是等使用者開啟 Agent 對話），所以每個 v0.6 存檔的檔案都一樣，少了就是壞了。
    - 已發布的 v0.5 打開 v0.6 寫過的存檔會出事（開關加密時只重新加密它認得的檔案，Agent 對話留在一把不存在的金鑰底下）。v0.5 唯一會擋的是資料庫版本號，而它的還原與搬移匯入連這個都不檢查。方案建議把 `config.json` 裡 `archiveMode` 的寫法換成 v0.5 解析不了的新格式：v0.5 在啟動任何服務之前讀設定，讀不了就起不來（讀 v0.5.0 的 `src-tauri/src/lib.rs` 與 `vault-core/src/config.rs` 確認過，不會退回預設值）。瀏覽紀錄的資料庫、金鑰、遷移都不動。用戶 2026-11-14 同意（「按你和 gpt 的建議修吧」），並要求不能再這樣臨時才發現：每個存下來的檔案都要寫版本號或註明哪些版本讀得了，先把不同版本互相打開會出的事想清楚、參考別的專案踩過的坑，定出一套以後加欄位、改資料庫都適用的做法。這份設計由 GPT 先出，審過後這一塊的擋舊版機制照它做，成為那套做法的第一個用例。
    - 這一塊只做後端到指令與事件為止；復原與更新畫面由前端那邊照方案寫的資料格式做。
    - 方案把「不做 Agent 對話就進不來」和「改善現有行為」分開了，後者另成後面的 block（見 BACKLOG `WORK-VAULT-FOLLOWUPS-2026-11`）。
  - 第一步完成（2026-11-14）：把現在每個操作對存檔做了什麼寫成測試，程式一行沒改。
    - `src-tauri/crates/vault-worker/tests/vault_lifecycle/`：第一次打開、備份、快照、還原、開關加密、改密碼、搬家匯出與匯入（空的與有資料的目的地）、重建索引、刪除所有資料，明文與加密各跑一次。每個情境走真正的 owner，結束後列出資料夾裡的每個檔案、每個標記字串落在哪些檔案裡，和 `expected/` 裡寫死的結果比對。預期值不從程式自己的清單算出來。
    - `support/expected_root.rs` 是另外獨立寫的一份「資料夾裡允許有什麼」，每個情境都拿它檢查有沒有不認得的檔案。它和之後的那張表故意由不同的人寫，不互相產生。
    - `vault-crypto/tests/historical_labels.rs` 釘住八個金鑰標籤的位元組與導出結果；另有測試釘住五個資料庫路徑、各資料庫的遷移紀錄。
    - 驗過這些測試真的會紅：故意從刪除清單拿掉一個資料夾、從搬家清單拿掉一個資料庫、從快照清單拿掉一個資料庫，三次都失敗在對的地方。
    - 還沒涵蓋：複製到最後一個資料庫時取消。v0.5.0 發布版實際寫出來的存檔 2026-11-16 補上（`tests/e2e/upgrade-v05.spec.ts`，樣本是 v0.5.0 自己的 app 在另一台機器上做的，見第六步）。
    - 測試順帶重現了三件已在 BACKLOG 的事：搬家會丟掉網站分類與已存網頁文字的索引（`WORK-VAULT-FOLLOWUPS-2026-11`）；加密存檔裡已存網頁文字與瀏覽器檔案副本是明文（`WORK-ENCRYPT-AT-REST-ALL`）；還原的註解說會重建空的來源證據，實際上是原樣還原。測試照現狀寫，註明是待修的行為。
  - 第二步完成（2026-11-14）：五十處清單換成一張表，行為沒有變。
    - 新的 `vault-layout` crate（不依賴任何東西、不做檔案讀寫）：73 列，每一列是存檔資料夾裡的一個資料庫、檔案、資料夾或一類檔案，回答 15 種操作各自怎麼處理它。快照、還原、搬移、開關加密、改密碼、at-rest 檢查、用量、保留、健康檢查、刪除所有資料、舊格式轉換現在都從這張表讀。說明在 `docs/architecture/archive-layout.md`。
    - 少寫一列、新增資料庫沒有對應的一列、新增操作而某一列沒回答、某一列漏答一題，都編譯不過；`vault-layout/tests/compile_fail.rs` 用真的原始碼驗這四種。
    - 第一步的測試與 `expected/` 一個位元組沒動，全過；完整檢查通過（E2E 131 + 9 + 1）。
    - 表裡有些答案看起來不對，是照現狀搬的：搬移不帶洞察資料庫、加密存檔裡的網頁文字與瀏覽器檔案副本是明文、還原與匯入留下的舊一代不算進用量也不受保留期限管、各個操作對資料庫的伴隨檔（`-wal`、`-shm`、`-tshm`）處理不一致、匯出到存檔資料夾根目錄的搬家檔刪除所有資料時刪不到。每一項都在 BACKLOG，這一步不修。
    - `vault-store` 的 `Config.keys` 仍是固定長度的陣列（長度現在跟著資料庫數目走）；第一步的測試直接給它賦值，所以這個公開型別沒有換成別的容器。
  - 第三步完成（2026-11-14）：自己編出來的版本不再使用已安裝 app 的資料夾。
    - 規則在新的 `vault-build` crate（只依賴標準庫），編譯時決定：只有發布流程打包、而且不是 debug 的版本才是「正式發布版」，其餘（`desktop:dev`、`desktop:dev:bridge`、`desktop:build`、本機的 `cargo build --release`、測試、Windows 測試包）都是「開發版」。明確指定的 `CHB_PROJECT_ROOT` 照舊優先；空字串改成報錯。說明在 `docs/architecture/build-identity.md`。
    - 開發版有自己的：資料夾（macOS `~/Library/Application Support/com.yi-ting.pathkeep-dev`）、鑰匙圈服務、排程標籤、登入項目、安裝包名稱與識別碼、Windows 升級碼；不載入更新器。app 裡顯示的名稱仍是 PathKeep。正式版的每個名稱都有測試照字面釘住。
    - 發布把關：兩個執行檔都能回答 `--build-identity`（在打開任何東西之前）；`release:build` 建完後解開每個安裝包，確認裡面的桌面程式與 worker 都是正式發布版而且互相一致，否則不上傳。原本的 `release:check` 改名 `release:check:config`（只看設定），`release:check` 現在要給它安裝包。
    - 審查時拿掉 GPT 多做的四塊（各有理由，寫在架構文件的表裡）：WebView 儲存另開一份、Linux 執行檔改名、發布腳本自己打包一份 `.app.tar.gz`、只有開發版看得到的三語錯誤訊息。
    - 驗過測試真的會紅：把七條隔離規則逐條改壞，六條有測試擋住；沒擋住的一條（鑰匙圈原生保護）和「實際解析出來的是開發資料夾」補了測試，GPT 各自改壞確認過。
    - 還不能證明：安裝包檢查只對合成的安裝包跑過。真的 MSI／NSIS／DEB／RPM／AppImage／DMG、以及在 Apple Silicon 上執行 Intel 版，要等發布流程實跑（BACKLOG `WORK-RELEASE-REHEARSAL-V06`）。Windows 與 Linux 的路徑斷言有寫、但只在各自的平台上才會執行。
    - 跟著改變的用法：`desktop:dev:bridge` 原本是「在瀏覽器裡看自己的存檔」，現在開的是開發資料夾。Windows 測試包變成開發版，會和已安裝的 PathKeep 並存而不是升級它，所以測不了升級；升級（含第六步用真正的 v0.4.0／v0.5.0 對 v0.6 存檔的測試）要用正式發布版身分的建置。
  - 第四步完成（2026-11-14）：動資料夾之前先判定這份存檔能不能用。這一版還不寫新格式（格式等級是 0），所以 v0.5.0 仍然打得開它寫過的存檔。
    - 判定在 `vault-core/src/admission.rs`，只讀不寫：讀 `config.json`，認得兩種 `archiveMode`（v0.4／v0.5 的單一值、帶版本宣告的新格式），結果是可以用、全新、有未完成的操作、或拒絕並給原因（需要較新版本才能讀、需要較新版本才能改、設定檔格式太新、設定檔不見、讀不了、內容不對、版本宣告不合法）。說明在 `docs/architecture/archive-compatibility.md`。
    - 每個入口動手前都重讀磁碟上的設定檔：桌面啟動（開視窗、取鎖、建資料夾、寫日誌、接續未完成的刪除與安裝、鑰匙圈、App Lock 之前）、worker 指令（修剪排程日誌與啟動 app 之前）、讀寫設定、打開存檔、開關加密、改密碼、快照、還原、搬移匯出入、保留、備份、鑰匙圈與排程。還原與匯入另外先看來源自己的設定檔，再碰目的地。
    - 被拒絕時：背景啟動與排程以狀態 1 結束、原因寫到 stderr；使用者自己打開時不開視窗，跳三語的系統對話框後結束。資料夾裡的每個檔案（包含鎖檔與日誌）、鑰匙圈、排程都不動。
    - 存檔的版本宣告原樣保留：儲存設定、開關加密、快照、匯出時，寫回去的是讀進來的那一段位元組。
    - 沒有設定檔時怎麼判定：存檔成員表（`vault-layout`）多了一欄，每一列自己回答「這個檔案在沒有設定檔的資料夾裡出現，算不算有存檔」，漏答編譯不過；表裡沒有名字的檔案跟著它所在的資料夾走，資料夾最上層的答案是「不算」。算的有：`archive/`、`derived/`、快照、隔離區、已存網頁文字、還原留下的舊一代、App Lock 密碼、轉換到一半的舊格式暫存。不算的有：鎖檔、日誌、當機報告、排程紀錄、稽核紀錄、沒做完的暫存資料夾、寫到一半的暫存檔、模型、整合設定、匯出、最上層不認得的檔案。
    - 和最初的設計（「有任何不認得的東西就算需要修復」）不同的地方，理由與取捨寫在架構文件：
      - 資料夾最上層不認得的檔案不算存檔（`.DS_Store`、使用者匯出到資料夾裡的檔案）。不然「刪除所有資料」之後留下的匯出檔會讓人永遠回不到新手引導。
      - 未完成的刪除、安裝、v0.3 的匯入／改密碼／還原，照舊自動接著做完，不算需要修復。這幾個操作本來就會讓設定檔暫時不存在，一律拒絕等於每次當機都卡死。設定檔還在而且需要較新版本時，一律不接續（改之前，一個留在新版存檔裡的刪除標記會讓舊版在啟動時把整份存檔刪掉；有測試用真正的 app 跑過）。
      - 沒有設定檔時，讀不出來的刪除標記與安裝紀錄不照著做。
    - 這條規則第一版是從「刪除所有資料會留下什麼」反推的，連續漏了三種情況，每一種都會把使用者永久擋在門外：排程的執行紀錄、匯入到全新資料夾時自己的暫存資料夾、裝了自動備份的人刪除所有資料時排程移除寫下的紀錄。前兩種是既有測試擋下的，第三種是獨立審查讀出來的。所以改成上面那一欄，並用兩個測試守住：完整刪除（含安裝了自動備份、資料夾裡有 `.DS_Store` 與匯出檔）之後能重新初始化；用真正的 app 在空資料夾第一次啟動後，留下的東西仍被判為全新。
    - 測試：GPT 先寫了每個入口的測試（改之前 57 個失敗、13 個通過），實作照這些測試寫。改了它的兩個案例，都是上面的決定：它要求「最上層不認得的 `.db` 算需要修復」與「沒有設定檔時不接續未完成的刪除與安裝」。補了：沒有設定檔時的逐列判定表（預期值逐列手寫）、上面兩個守門測試、未完成的刪除與安裝真的會做完。
    - 改了兩個既有測試，行為是刻意變的，原因寫在測試旁：v0.3 的啟動修復遇到讀不懂的設定檔，原本用呼叫端給的設定蓋過去，現在回報並保持原樣（呼叫端的設定常常是預設值，而讀不懂的設定檔可能是更新的版本寫的）；排程備份遇到讀不懂的設定檔，原本會在資料夾裡記一筆「設定錯誤」的執行紀錄，現在不寫（原因在 stderr，打開 app 也會說同一件事）。
    - 驗過測試真的會紅：表裡八個答案逐一改錯，判定表八次都失敗在對的列；拿掉「接續刪除前先判定」與「建資料夾前先判定」，各有測試失敗。拿掉「owner 每個請求都先判定」沒有任何測試失敗，表示它是多餘的（每個請求本來就會先讀設定），已移除。
    - 審查：實作是 Claude 寫的，另派一個 Opus 做唯讀的獨立審查（只給程式與規則文件，不給結論）。它找到的成立的問題都修了並寫成測試：上面的第三種漏判；被拒絕之後點 Dock 圖示或再開一次 app 仍會開出視窗（現在擋住）；寫到一半的暫存檔在 `archive/` 底下會被當成存檔；匯入到設定檔損壞的資料夾會失敗；設定檔或版本宣告寫成陣列時會被當成物件讀進來。沒有修的：設定檔還在時，讀不出來的刪除標記仍會照舊把刪除做完（既有行為，標記是一次寫完整的，讀不出來只會是磁碟損壞）。這一步沒有經過 GPT 的獨立邏輯審查（額度留給第五步）。
    - 還不能證明：版本較高但這一版仍可寫的存檔，經由真正的 owner 開啟並儲存後版本宣告不變（等級 0 時任何版本宣告都被拒絕，現在只有編解碼層的測試；5c 補上：打開、存設定、切換加密、還原都逐位元組保留）；「需要較新版本才能改」經由真正的 owner 的拒絕（5c 補上：每個入口都測）；前景的對話框沒有測試驅動；v0.5.0 實際寫出的存檔（2026-11-16 補上，`upgrade-v05.spec`）；Windows 與 Linux 上的行為（Linux 上的發布版 2026-11-16 用 C10 驗過，見第六步；桌面啟動測試只在 unix 編譯，CI 還沒看過這個 commit）。
    - 第五步要記得：帶版本宣告的設定檔目前經由通用 JSON 值解碼，重複的鍵不會被拒絕（等級 0 時走不到）。5c 已處理：任何一層物件裡出現重複的鍵，設定檔就算損壞（`archive-control-invalid`），有測試。
    - 發布前還缺的：被拒絕時只有對話框。設定檔損壞或不見時進不了「從安全快照還原」，也沒有「重新建立設定」這條路（BACKLOG `WORK-ARCHIVE-REFUSAL-SCREEN`，v0.6.0 發布前必須完成）。
    - 沒做：GPT 提議延後寫入鎖檔裡的 PID（鎖檔不是存檔內容，為它改鎖的介面不值得）；macOS 上排程自己把輸出導進 `schedule/logs/`，那是系統在 worker 啟動前開的檔，app 擋不了，記為已知限制。
    - 完整檢查通過（E2E 131 + 9 + 1）。過程中 Insights 的一個 E2E（同一個搜尋在多個瀏覽器只算一列）在晚上會失敗，和這一步無關：合成資料只產生到「現在」為止，當天較晚的瀏覽還沒進來，所以「台北天氣」在不在前五名會隨時段變；測試原本假設它一定在，改成畫面要和手算的結果一致。
    - 欄位結構的守門：存到磁碟的 JSON 紀錄，結構從實際序列化的型別產生，和 repo 裡的快照比對（`vault-core/tests/persisted_schema/`）。改了任何一個欄位，測試就失敗，必須在同一個 commit 改快照並在 `formats.json` 寫明舊版讀到會怎樣；已發布的格式版本連快照都不能改，要改就得升版本。驗過：把設定檔的一個欄位在磁碟上改名，測試失敗。目前納入八種紀錄（設定檔、安裝日誌、刪除標記、兩個 App Lock 紀錄、快照的檔案清單、搬家檔的清單、排程的執行紀錄）；還沒納入的（資料庫欄位裡存的 JSON、搜尋與向量索引自己的清單檔等）列在架構文件與 BACKLOG `WORK-ARCHIVE-INVARIANTS`。
    - 獨立審查第二輪（同一個 Opus，針對新加的那一欄與第一輪之後的改動）：上一輪的問題確認已修，73 列答案逐列看過沒有寫錯的。新找到並修掉的：使用者在 Finder 或檔案總管點進 `archive/` 等子資料夾時，系統留下的 `.DS_Store`、`desktop.ini` 會被當成存檔內容（新手引導的儲存位置那一步就有按鈕會打開資料夾），現在這類檔案在任何一層都不算；被拒絕的對話框還開著時再啟動較新的版本會沒有反應（被拒絕的那一個不再佔用「正在執行」的位置）；v0.3 的舊日誌放在新格式存檔旁邊、設定檔又不見時會被當成未完成的操作而進新手引導（現在只有舊格式的存檔才認這些日誌）；排程備份在讀設定之前就寫執行紀錄；匯入讀目的地設定時把讀取失敗也當成「沒有設定」。每一項都有測試，其中兩項另外改壞驗證過。
    - 補的守門測試：設定檔損壞或遺失時，還原與匯入仍然可行（之前只是寫在文件裡）；第一步記下的每一份資料夾清單拿來重播（刪除後那一份必須判為全新，其餘拿掉設定檔後都必須判為「設定檔不見」），這些清單是別人在這條規則存在之前寫的；表裡「刪除時保留」的每一列都不得被判為存檔。
    - 手動跑過一次前景啟動被拒絕：程式停在對話框等待，原因寫到 stderr，資料夾與測試用的鑰匙圈、排程目錄都沒有被動到。對話框的內容與按掉後的結束狀態碼沒有驗（讀程式確認會以 1 結束）。
    - 從這一步起後端由 Claude 寫（GPT 額度快用完，用戶 2026-11-14 指示只把最關鍵的部分留給 GPT）。
  - 第五步進行中（2026-11-15）：寫入新格式、把 Agent 對話併進存檔。從這一步起後端全部由 Claude（Opus）寫，GPT 與 advisor 額度已用完；核心部分改送 ChatGPT 5.6 Pro 審查。拆成三小步：
    - 5a 完成：安裝與「刪除所有資料」做到一半當機時，`config.json` 永遠在。安裝把設定檔複製進備份、用一次改名換上新的（回滾也是），不再先搬走；會讓設定檔消失的安裝直接拒絕。刪除所有資料：先寫中途紀錄，把設定檔換成空的、未初始化的（保留版本宣告，背景工作看到就停），刪資料、清鑰匙圈、移除排程，再用「沒有設定檔時怎麼判定」的同一條規則獨立掃一遍，還有存檔資料就不收尾；最後移除紀錄，最後的最後才移除設定檔。兩種中途紀錄改用 v0.5 不認得的新檔名（`archive/.pk-install-v2.json`、`.pk-wipe-v2.json`），帶身分與版本，不是這一版寫的就不照著做；v0.5 留下的舊檔名照舊接著做完。每個中斷點都有測試。
    - 5a 送 ChatGPT 5.6 Pro 審（45 分鐘）：四個 A、兩個 B。逐條驗證後：三個 A 與兩個 B 成立（安裝紀錄沒有綁定所在的資料夾、刪除紀錄沒有綁定使用者確認刪除的那份存檔、跨目錄改名的刷寫順序與「兩邊都找不到原檔」時仍當成功、設定儲存可能在刪除完成後把已初始化的設定寫回去、寫到一半的暫存檔在刪除後留下），修正已提交（見下一項）；一個 A 不成立（安裝類操作沒有拿跨行程鎖：存檔只有一個 owner 行程能開，改名前 Store 已暫停並關閉）。判斷與理由在交接資料夾 `review-5a/TRIAGE.md`。
    - 5a 審查修正完成：安裝紀錄改記相對於存檔資料夾的路徑，只有它點名的備份資料夾（開始安裝時隨機命名）真的在這個資料夾裡才會回滾，被搬家的整個資料夾照樣能復原，被帶進別的資料夾的紀錄一個檔案都不動；原本存在的檔案若「原位與備份都找不到」就停下並保留紀錄，不再當成功；移動檔案時先刷寫目的地、新資料夾先刷寫再放東西進去。刪除紀錄記下使用者確認時設定檔的雜湊與它寫入的空設定檔，資料夾裡已經是別的存檔時不刪、把紀錄丟掉；匯入、還原、舊格式轉換一律先把未完成的刪除做完（初始化本來就這樣），核心層在有未完成刪除時拒絕安裝；v0.5 的舊刪除標記放在帶版本宣告的設定檔旁邊時不照做。設定儲存、選單列設定、App Lock 密碼和刪除共用同一個操作閘，刪除完成後不會再被寫回已初始化的設定。刪除會一併清掉資料夾裡寫到一半留下的暫存檔。每項都有測試，其中五項另外故意改壞確認會失敗。設定儲存與刪除互斥這一項沒有專門的測試（要測只能靠計時，不可靠），靠的是同一把閘。
    - 5b 完成：Agent 對話的兩個資料庫與搜尋索引成為存檔表格的正式列（`archive/agent-history.db`、`derived/agent-history-read-model.db`、`derived/agent-history-search`），各有自己的金鑰標籤（三個新標籤用 Python 獨立算出的向量釘住）。表格每一列標明從哪一版格式開始有它；列出資料庫或檔案的地方都要傳入「這份存檔是哪一版格式」：打開中的存檔用它打開時讀到的版本，快照與暫存區用它們自己的 `config.json`，搬家檔用它的格式編號。這一版的格式等級還是 0，所以所有存檔都是舊格式，Agent 對話的資料庫不會被打開或建立。獨立的 Agent 對話存檔改用同樣的角色與路徑。
    - 5c 完成：這一版是格式等級 1，寫入版本宣告。新建的存檔一開始就有宣告和七個資料庫。v0.4／v0.5 的存檔第一次被這一版打開時依序：寫一筆「正要建立哪些資料庫」的紀錄（和安裝紀錄同一個檔名，v0.5 不認得）、寫宣告、建立空的 Agent 對話資料庫、移除紀錄；之後再打開什麼都不寫。中斷點都接得上：宣告前當機，紀錄只丟掉，它點名的檔案一個都不動（這之間 v0.5 可能打開過資料夾，建了其中某個資料庫並寫入）；宣告後當機，點名的檔案刪掉重建（寫到一半的也一併處理）。有宣告的存檔缺了資料庫、又沒有紀錄說正在建立，拒絕打開（`archive-store-missing`），不讓底層默默建一個空的頂替；紀錄點名的不是資料庫，也拒絕，什麼都不刪。
    - 還原、匯入、舊格式轉換裝上的存檔保留被取代那份的宣告；來源的宣告三個數字都不低於它時才改用來源的，互有高低就拒絕（`archive-compatibility-conflict`），舊快照不會把宣告降下來。v0.5 的快照與搬家檔（五個資料庫）還原或匯入後，Agent 對話的兩個資料庫是空的，被取代那份的對話留在還原保留的上一代裡。搬家檔改為格式 3（多兩個 Agent 對話資料庫，read model 也帶，照 5b 定的表），v0.4／v0.5 在問密碼前就拒絕（實際讀過 v0.5.0 的程式：只收格式 2）。
    - 測試：建立過程三個中斷點各切一次再打開（含寫到一半的資料庫檔）；宣告前當機後由 v0.5 的 Store 打開並寫入，資料不被刪；缺資料庫拒絕且檔案逐一比對不變；紀錄點名非資料庫拒絕且什麼都不刪；v0.5 形狀的快照還原、v0.5 形狀的搬家檔匯入到空資料夾與已有存檔；較新版本的相容宣告經過打開、存設定、切換加密、還原逐位元組保留；v0.5 的刪除標記放在有宣告的設定檔旁不照做。十項故意改壞，十項都被抓到。生命週期測試在七個資料庫各放一個標記，走過第一次打開、備份、切換加密、改密碼、安全快照與還原、搬家匯出、匯入到空資料夾與已有存檔、重開、刪除所有資料；每份檔案清單的改動逐項比對，只多了 Agent 對話的檔案與標記，加密與否跟同一份裡其他資料庫一致。
    - 還沒做：新錯誤碼的介面文案與拒絕畫面（第六步與 `WORK-ARCHIVE-REFUSAL-SCREEN`）；用 v0.4／v0.5 實際二進位檔的測試（第六步；這次的「v0.5 形狀」是用這一版的程式在沒有宣告的資料夾上做出來的）。
    - 設定檔的寫入改用自己的短鎖（2026-11-15，用戶轉來的提醒：5a 審查修正讓設定儲存去拿「刪除所有資料」那把操作閘，而匯出、快照、清理、切換加密、還原、匯入也都整段拿著它，改設定可能要等好幾分鐘）。查證屬實。現在 `config.json` 有自己的閘（`vault-core/src/config/control_gate.rs`）：每個寫入者在閘裡讀、只改自己負責的欄位、寫回，只鎖寫檔那一下；`save_config` 要求傳入這把閘，漏拿編譯不過。長操作只在最後寫設定時拿，並以當下的設定為底，所以設定儲存不再等它們，期間存的設定也不會被蓋掉。「刪除所有資料」從讀出要清什麼到最後一刻都拿著。誰負責哪些欄位寫在 `archive-compatibility.md`「Who writes config.json」。
    - 順著查出並修掉的舊問題：修正加密狀態（`reconcile`）拿開啟存檔時的舊設定比對、也把它寫回去，會蓋掉之後存的設定，還會漏掉磁碟上已經不對的狀態；切換加密裝上的是開始時讀的設定（5a 修正後因為設定儲存要等才沒發作）；連結預覽的設定是整份覆寫、而且讀的時候沒鎖；刪除後，刪除前讀的設定若晚到，會在清空的資料夾裡寫出一個設定檔（現在拒絕，`archive-reset`）；設定儲存不能把存檔變成「已設定」（只有設定流程能）；API 金鑰只存給設定檔裡有的供應商；自動備份只裝給已設定的存檔；刪除所有資料要清的鑰匙圈與排程，改在拿到所有鎖之後才讀（追審的 B 項）。舊格式轉換是例外：照它被給的設定裝上（設定流程的選擇，或升級畫面的），文件寫明理由。
    - 測試：新增六個（worker 三個、core 三個），七種改壞都被抓到。沒測到：匯入在安裝那一刻重新取這台機器的設定（匯入過程中沒有能停下來的點可以插入一次儲存），靠讀程式碼確認。
    - 還原只退回瀏覽紀錄（用戶 2026-11-15 決定，來自 side agent 的提醒：原本整份一起退回，v0.5 的副本還原後對話全空，被換下的放在介面看不到、永遠不清的資料夾，而工具會自己刪舊紀錄）。Agent 對話永遠不被還原退回：副本與對話用同一把金鑰（只改過密碼也算，因為改密碼只重新包裝同一把金鑰）就原地不動；切換過加密就把對話轉成副本的金鑰一起裝上；這份存檔還沒有對話就給空的。判斷比對的是金鑰本身，不是金鑰檔（另一則提醒指出比對金鑰檔會讓改過密碼的人都得轉換，存檔打不開時還原不了）。存檔打不開時直接開對話自己的兩個資料庫來轉；對話是加密的又沒有金鑰時，在動任何東西之前停下，要求輸入目前的密碼（`agent-history-key-required`）。舊格式單一檔案快照的還原走同一條路。
    - 測試：新增四個（原地不動且是同一個檔案、改過密碼不轉換、切換過加密會轉換、存檔沒開時沒金鑰拒絕且檔案逐一不變、給了金鑰就轉換），三種改壞都被抓到；生命週期測試的還原與刪除情境改成預期對話留著，清單差異逐項核對只有「舊一代裡沒有對話檔」與「對話是還原前的內容」。
    - 發布前還要做的，記在 BACKLOG：從副本修復 Agent 對話的動作（`WORK-AH-REPAIR-FROM-COPY`）、恢復畫面遇到 `agent-history-key-required` 要問目前的密碼（`WORK-ARCHIVE-REFUSAL-SCREEN`）、有對話介面後還原對話框的說明要改（`WORK-AH-SCREENS`）。匯入搬家檔蓋過有對話的存檔時，對話要不要也留著：用戶 2026-11-15 決定兩邊都留，v0.6.0 一併做撤回（`WORK-IMPORT-KEEPS-CONVERSATIONS`）。
    - 還原、匯入換下的存檔變成一份安全副本（用戶 2026-11-15 決定，來自同一則提醒：原本放在根目錄的 `maintenance.bak-*`，介面看不到、用量不算、「釋放空間」不清，只有「刪除所有資料」會刪，每還原或匯入一次存檔就悄悄多一倍）。現在放在 `raw-snapshots/maintenance/before-restore-*`、`before-import-*`，在「從安全副本還原」的清單裡顯示為「還原之前」「匯入之前」，算進磁碟用量的快照、「釋放空間」照快照的規則刪，不會自己被刪；還原它就是復原那次還原或匯入。安裝紀錄記下副本的位置（只接受這個資料夾的安裝會用的位置），新存檔裝好之後才搬過去並封存校驗碼，所以裝好之後當機，下次啟動也會把副本做完。副本不留搜尋索引（還原會自己重建）；還原留著對話時副本沒有對話，副本驗證不要求它們。換下的若是空資料夾（匯入到空的資料夾）就不留副本；換下的設定檔若讀不出來、封存不了，副本照樣保留、算進用量、可釋放，只是不出現在還原清單。舊格式轉換換下的只有轉換前的設定檔，照舊留在 `maintenance.bak-*`。匯入結果的欄位改名為 `keptPreviousAsCopy`，照實際有沒有留副本回報。介面：還原清單多「還原之前」，還原與匯入的警告改成「目前的存檔會保留為一份安全副本，之後還能還原回來；它佔用的空間和存檔差不多」，三語。
    - 測試：新增四個（還原後副本在清單裡、沒有搜尋索引與對話、還原它能回到原狀且又留一份；新存檔裝好後當機，啟動後副本照樣做好並能還原；匯入到空資料夾不留東西、蓋過存檔留一份能還原的「匯入之前」；安裝紀錄指向別處時拒絕且什麼都不搬），中斷回滾的舊測試加上「不留副本」。九種改壞都被抓到。生命週期測試的還原、匯入、刪除前三份清單（各兩種加密）逐項核對，差異只有「被換下的檔案從 `maintenance.bak-*` 搬到副本、少了搜尋索引、多了封存檔」。
    - 「釋放空間」逐份列出安全副本（2026-11-15，用戶轉來的另一則提醒，查證屬實）：原本永遠保留最新一份能開的副本、其餘全刪，所以還原或匯入後剛做出的副本（和存檔一樣大）刪不掉，剛拿來還原的那份反而被刪；預覽的「快照」大小也把保留的那份算進去，按鈕說的比實際刪的多。這條規則只在程式裡（2026-10-07 從 SQLCipher 版搬過來），沒有寫進任何定案的文件。現在每份安全副本各一列（哪次操作之前、建立時間、整份的大小），預設不勾，勾哪份刪哪份，最新的一份也一樣；勾了所有能還原的副本時，對話框說刪完就沒有副本可以還原了。原本的「快照」一列改叫「瀏覽器歷史檔的複本」：備份時存下的瀏覽器歷史檔與無法用來還原的副本，不含任何列出的副本。執行時拿到存檔操作閘之後才列一次副本，等待期間別的操作剛做出的副本不會被一起刪；請求點名的不是列出的副本就整個拒絕（`copy-not-listed`），什麼都不刪；符號連結只刪連結本身。還原清單上副本的大小改成整份的；預覽不再需要打開的存檔。三語。
    - 測試：六個，在改程式之前寫好（舊的介面下編譯不過，所以改用故意改壞驗證：保留最新一份、快照一列連副本一起刪、先列副本再等閘、舊格式副本只刪主檔、任何路徑都照刪、跟著符號連結走、刪了副本留著紀錄、快照一列刪掉副本的紀錄，八種都被抓到）；舊的「最新一份永遠保留」測試拿掉。端對端 `free-space.spec.ts`（接在還原之後）：只勾「還原之前」刪掉，按鈕的大小等於那一列，「匯入之前」還在、還原清單剩它，歷史筆數不變。
    - 用戶轉來的提醒（2026-11-15，查證屬實）：還原一份開加密之前的副本，存檔會變回不加密，Agent 對話被解密、以明文寫到磁碟上（上一項「切換過加密就把對話轉成副本的金鑰」做的正是這件事，測試也釘住了）；還原也會把密碼換回副本當時的舊密碼。用戶決定：還原保留目前的加密方式與密碼，副本的瀏覽紀錄在還原時改用目前的金鑰，對話完全不動。
    - 已做：還原保留存檔的加密方式、金鑰與密碼。副本和存檔同一把金鑰（只改過密碼也算）就直接裝上；不同就像切換加密那樣逐表重寫成存檔的金鑰；存檔現在沒加密，加密的副本就還原成不加密。存檔的金鑰檔留著，副本的不裝上；存檔加密時，副本的密碼只用來打開副本，工作階段記住的仍是存檔的密碼。Agent 對話一律原地不動，「轉換對話」那條路拿掉了；存檔還沒有對話的資料庫時給空的、用存檔的金鑰。判斷存檔有沒有加密看金鑰檔（第一次打開時寫的暫存金鑰檔也算）或呼叫端給的金鑰，不看設定檔（可能就是壞掉的那個），也不看資料庫檔頭（壞掉的資料庫會亂掉）；資料夾裡沒有存檔就沿用副本的加密。存檔打不開又是加密的，要給目前的密碼才還原，否則在動任何東西之前停下（`archive-current-password-required`，取代 `agent-history-key-required`）。
    - 順著做的同一類：App Lock 與「鑰匙圈記住金鑰」也維持這台電腦現在的設定，照匯入既有的規則（`keep_machine_settings`），否則還原副本可能把 App Lock 關掉、或把金鑰存進使用者已經不用的鑰匙圈。副本的其他設定照舊跟著回來（沒決定，記在 BACKLOG）。worker 那段說「還原會重建空的來源證據」的過時註解一併改掉。
    - 介面：還原對話框說明「密碼和加密方式維持現在的樣子」，密碼欄加提示「保存這份副本時存檔使用的密碼，還原後仍然使用目前的密碼」，副本與存檔加密方式不同時多一句說明（會用目前的密碼加密、要多花時間；或存檔沒加密所以還原後也不加密），三語。
    - 測試：還原測試改寫成七個（同金鑰原地不動、改過密碼後密碼不變且舊密碼打不開、開加密前的副本還原後全部加密且只有目前的密碼打得開、存檔已關加密時加密副本還原成不加密且金鑰檔沒回來、兩次切換加密後的副本改寫成目前的金鑰、存檔沒開時沒金鑰拒絕且檔案逐一不變、App Lock 與鑰匙圈設定保留），加密存檔的「還原之前」副本能用當時的密碼還原；新測試先在舊做法下失敗；七處故意改壞都被抓到。舊格式單檔快照的測試改成存檔加密與否兩種，都驗證保留存檔自己的加密。新增端對端測試 `restore.spec.ts`（接在搬家之後）：從「匯入之前」的副本還原（金鑰不同，走重寫），之後只有目前的密碼打得開、鑰匙圈裡的金鑰照樣能開，清單多一份「還原之前」。
    - 審查 A2/A3 修好（紀錄被帶進別的資料夾或副本時，會動到那邊的存檔）。第二版草稿送 GPT-6 Pro 審查：草稿不可靠（長度加時間會把換上的檔案當成原檔、遞迴刪除中斷後就再也認不出來、inode 會被重用也會跟著 `cp` 留下），另外在已提交的代碼裡找到兩個會丟資料的問題，都先重現才修：資料夾沒有權限時，升級把讀不到的 Ask 對話與洞察當成不存在、重建成空的；安裝發布時回報錯誤，記憶體裡回滾了，磁碟上的紀錄卻說已發布，之後的恢復把兩代資料混在一起。第三版的原則是紀錄只動自己的檔案，認不出來就什麼都不做，任何檔案系統都一樣：
      - 安裝紀錄：檔案在哪裡就說明安裝對它做過什麼。備份資料夾在安裝開始時用新的隨機名字建立，只有安裝會往裡面搬，所以備份裡有的就是被搬出原位的原檔。回滾要把原位的檔案拿走之前，逐位元組確認它就是這次換上的那個（SHA-256，大檔分段平行算；資料夾看底下檔案的內容，不看時間、不看 `.DS_Store`），不是就整個停下、紀錄留著。設定檔把紀錄綁在自己的資料夾：原位的設定檔是安裝前或安裝後那份才開始回滾，沒有設定檔就什麼都不做。拿走的檔案改名進暫存區，回滾每一步都是一次改名或一次原子寫入，中斷後下次啟動接著做。發布回報錯誤時不在記憶體裡回滾，下次恢復照磁碟上的紀錄走。v0.5 的安裝紀錄旁邊有版本宣告時放到一邊、不執行。
      - 不用 inode、也不用長度加時間：exFAT／FAT 每次搬移或掛載都換號（磁碟映像實測、Linux 核心原始碼）；長度加時間分不出同樣長、在檔案系統時間精度內寫的兩個檔案，沒保留時間的拷貝又認不得自己。內容在任何檔案系統、任何忠實拷貝下都一樣。
      - 存檔升級（加 Agent 對話的資料庫）：新資料庫先在 `staging/creating-*` 建好、關閉、寫入磁碟，再寫紀錄、蓋版本宣告，然後一個一個改名搬進原位，只搬到空著的位置，原位已有的一律不動。版本宣告之前中斷，只丟掉紀錄和那個資料夾；之後中斷，把資料夾裡有的搬進去、資料夾弄丟的重建。只有「找不到」才算不存在，其他錯誤在寫紀錄之前就停。`-wal`／`-shm` 在、主檔卻不在時拒絕。
      - 刪除所有資料：先把要刪的東西各用一次改名搬進資料夾裡的 `wipe-trash-*`，全部搬好、紀錄寫上「已提交」才真的刪。提交之前失敗，同一次呼叫裡全部搬回、放回原本的設定檔；當機則由下次啟動搬回。提交之後下次啟動把它做完。紀錄記下確認時的設定檔原文與要寫的空設定檔，資料夾裡的設定檔是其中之一才動作，否則丟掉紀錄、什麼都不碰；搬回時只放到空著的位置，放不回的留在 trash，下一次刪除會列出並刪掉。中途拷貝出去的副本對紀錄來說是同一個資料夾，提交前拷貝的會拿回自己的存檔。原本沒有設定檔時先寫空設定檔再寫紀錄。再按一次「刪除所有資料」會先處理上一次的紀錄，免得蓋掉還沒清的 key。提交之後才失敗時，對話框改說「刪除沒有做完，重新設定之前會先做完」（三語），不再說「沒有刪除任何內容」。
      - v0.5 的刪除標記只在沒有設定檔時才接著做（v0.5 寫完標記立刻刪設定檔，讀 v0.5.0 原始碼確認）。GPT 指出沒有設定檔也不能證明標記屬於這個資料夾，記在 BACKLOG，等拒絕畫面做好後改成問使用者。
      - 測試：安裝紀錄 28 個，新的 8 個在舊實作與第二版草稿下都失敗，9 種故意改壞都被抓到；升級 13 個（每一步中斷、資料夾弄丟重建、只剩 log 拒絕、沒有權限、紀錄帶到別處、版本宣告前建好的不搬進來），10 種故意改壞抓到 9 種（漏的是寫入磁碟的同步，只有真的斷電看得出來）；刪除 20 個，每個持久化步驟中斷後撤銷或做完、逐位元組比對，13 種故意改壞都被抓到。
      - 順帶查到：資料夾路徑是相對路徑時升級會失敗（`tempfile` 給的是絕對路徑，只有 worker 的測試抓到，已修）。完整檢查有一條舊測試開始失敗：Turso 0.8.3 對從磁碟打開的 store 不走收藏表的複合主鍵索引，每次啟動後都是這樣，只是測試之前看的是剛建好的 schema；轉換驗證的分頁指定索引繞過，其他查詢記在 BACKLOG `WORK-TURSO-COMPOSITE-KEY-PLANS`。
      - 第二輪（GPT-6 Pro 的設計審查，九項加兩條提交契約；逐項查證，兩項先用測試重現成「打不開」）：
        - 安裝紀錄：每個被換掉的原檔都記下內容，回滾只放回內容一樣的原檔、只把內容一樣的原檔留在原位。拷貝到一半的副本（備份裡的原檔變短，或少一個原檔）以前會放回截斷的檔案、把完整的新檔丟掉，或把其他檔案退回去而留下新存檔的資料庫；現在停下、什麼都不動。
        - 匯入到新資料夾、或還原修補沒有設定檔的資料夾，在設定檔落地前中斷，以前每次啟動都被當成「設定檔不見的存檔」拒絕，永遠打不開（重現過）；現在本版紀錄裡有「安裝會帶來設定檔」就判為中斷的安裝，由恢復照紀錄處理。exFAT 上蓋過設定檔的改名斷電後可能沒有設定檔，也一樣：備份裡的副本內容對得上就寫回。這推翻了第一版「沒有設定檔就什麼都不做」的決定（那樣是另一種打不開）。
        - exFAT／FAT32 改名到一半斷電，一個檔案可能掛在兩個名字下，刪掉一個名字會釋放另一個還在用的空間。安裝回滾、升級、刪除的撤銷都不再刪可能和原位檔案共用資料的名字：安裝與升級把它移進 `quarantine/`，刪除的撤銷搬進 trash 並留著 trash。用硬連結當兩個名字測。
        - 所有搬進原位的改名都改成「目標有東西就失敗」（macOS `renamex_np` + `RENAME_EXCL`、Linux `renameat2` + `RENAME_NOREPLACE`、Windows `MoveFileExW` 不帶取代旗標；`windows-sys` 已是其他兩個 crate 的直接依賴、同一版本），只有安裝時蓋過設定檔那一次照設計取代。
        - 刪除所有資料：搬動前把要搬的項目記進紀錄；撤銷時以使用者確認刪除的那份存檔為準整份放回，原位現在的東西和紀錄外出現的東西搬進 trash 的 `displaced/`（不然資料庫旁會留著別份的 `-wal`／`-shm`）；紀錄裡的項目兩邊都不在就停下。紀錄對不上資料夾時，把確認刪除的設定檔寫進 trash（紀錄是它唯一的副本）。寫 commit 本身回錯時不在同一次呼叫裡搬回，回報新的 `archive-wipe-stopped`（三語文案），由下次啟動照磁碟上的紀錄走。空設定檔一律帶版本宣告（存檔沒有就用本版的），0.5 不會把刪到一半的資料夾當第一次啟動。這也推翻了第一版「原位有東西就留著、項目留在 trash」的決定。
        - 刪除在最後一步之前中斷、只剩帶版本宣告的空設定檔時，重新設定後打不開（`archive-store-missing`，重現過）：設定寫入時，磁碟上的設定檔還沒初始化就不沿用它的版本宣告，新存檔在 stores 建好後才蓋上。初始化在處理完刪除後先做一次安裝恢復（在擁有權鎖底下）。
        - 升級只建這一版新增的資料庫；v0.5 的存檔少了自己的資料庫（Ask 對話、洞察）時拒絕打開，不再建成空的、蓋上版本宣告當作升級的一部分。一個資料庫都沒有的資料夾是新存檔，全部建。
        - 只記在文件、不改的：外部程式在恢復進行中寫資料夾、舊的已提交刪除紀錄清掉別的存檔也在用的鑰匙圈項目、升級紀錄被帶進另一份缺資料庫的存檔、跨磁碟的改名、兩個名字一起刪除的那一瞬間（`archive-compatibility.md`「What these records do not cover」）。
        - 資料夾內容的指紋（安裝紀錄靠它確認放回的是原檔）原本把每個檔案寫成「路徑、tab、內容」一行再串起來；檔名或符號連結的目標裡有 tab、換行時，兩個不同的資料夾可能算出同一個值，不是 UTF-8 的連結目標也都會印成同一個 `�`。改成每個名字取原始位元組、每一欄前面帶長度（GPT 上一輪列的小問題，送第二輪程式審查時還沒修，已在說明裡註明）。測試一個，三種寫法（原本的、不帶長度的、連結目標照印的）各在自己那一項失敗。
        - 測試：安裝 31 個（新的 7 個，其中 6 個確認在舊實作下失敗；帶進別的資料夾的那個多一種「那邊只有設定檔」）、刪除 23 個（新的 6 個在舊實作下失敗）、升級 15 個（新的 2 個在舊實作下失敗）、接納總表加四列、不取代的改名一個；worker 的 78 個照過（一個手寫的刪除紀錄補上要搬的項目）。28 種故意改壞全部抓到（這一輪 23 種；第一輪的安裝規則照新程式改寫 5 種，其中「原位是別份設定檔也照寫回」原本沒被抓到，補了上面那種情況）。完整檢查另外抓到一個自己寫錯的：升級移除建立資料夾時，把資料夾裡所有和存檔同內容的檔案（鎖檔、旁邊建的 scratch）都當成兩個名字移進 quarantine；改成只比對紀錄要搬進去的 store，測試改成 quarantine 裡只能有那個 store（先確認舊寫法下失敗）。
      - 第三輪（2026-11-15，GPT-6 Pro 審第二輪的程式，30 分鐘，結論「這版仍不建議發佈」：八個 M、五個 S；逐項查證全部成立，判斷與理由在交接資料夾 `review-a2a3-r2/TRIAGE.md`）：
        - 刪除完成時不再刪「目標位置上現在的東西」。commit 只證明使用者確認刪除的是 trash 裡的東西；中斷到下一次啟動之間資料夾可能離線過，位置上的可能是使用者自己放回來的（從備份還原）。現在只刪自己的 trash，外面看起來是存檔的東西記進日誌、原地不動，資料夾之後讀成設定檔不見的存檔。這推翻第一輪「commit 之後出現在目標上的東西就地刪除」的決定（那條是為了停不下來的背景工作，現在由停工與 commit 前的掃描擋住）。
        - 刪除時同一個資料庫的主檔先搬、`-wal`／`-shm` 後搬，撤銷反過來，任何一步中斷，原位的主檔旁邊都是它自己的 `-wal`／`-shm`；主檔在原位、它的 `-wal` 卻還在 trash 裡不是任何一步中斷會造成的，撤銷停下。GPT 建議刪除時替每個目標算內容指紋，沒照做：那要在「刪除所有資料」時把整份存檔（含幾十 GB 的安全副本）讀一遍，只為了一個罕見的撤銷；根本原因是順序沒有定。APFS 列資料夾是雜湊順序（實測 `-wal` 常排在主檔前），順序測試放 24 個資料庫、每個先寫 `-wal`。
        - 安裝發布後中斷，恢復在刪暫存與備份之前先核對每個檔案：新檔在原位且內容對，或還在暫存而原位空著（搬進去）；被安裝拿掉的檔案不在原位，或是原本的內容（搬回備份，備份已有就進 `quarantine/`）；新檔同時在原位與暫存（可能是兩個名字）時暫存那份進 `quarantine/`；其他情況停下、紀錄全留。之前直接刪：用「發布前後各拷一半」的資料夾副本恢復時，會把唯一一份新資料庫跟著暫存刪掉。同一次呼叫裡完成的安裝不再讀一次。
        - 安裝先放設定檔、回滾最後拿走。0.5 會打開沒有設定檔或沒有版本宣告的資料夾；之前安裝照配置表的順序（資料庫在前、設定檔在後），兩步之間 0.5 會讀到新舊混在一起的存檔。
        - 列刪除目標時讀不到（權限、磁碟錯誤）不再當成不存在，刪除在寫紀錄之前停下。
        - exFAT／FAT32 上寫設定檔時斷電，設定檔可能不見：第二輪只處理了安裝，升級（蓋版本宣告那一次）與刪除（寫空設定檔那一次）沒有。升級紀錄現在記下要寫的設定檔，刪除紀錄本來就有兩份；沒有設定檔的資料夾有這兩種紀錄時判為中斷的操作，恢復時寫回。紀錄要屬於這個資料夾才算：刪除紀錄要有它記的 trash（寫紀錄之前以隨機名稱建立），升級紀錄要有它建資料庫的資料夾、裡面的資料庫內容對得上。這個條件是自己補的同類缺口：照 GPT 的寫法只看「有沒有紀錄」，被帶進別的資料夾的紀錄會把別份存檔的設定檔寫進去，刪除紀錄的撤銷還會搬動那邊的檔案；先寫成測試重現才修。
        - 刪除撤銷時 `displaced/` 裡只有空資料夾也保留 trash（exFAT 上掛在兩個名字下的空資料夾有自己的空間）。
        - 「改名斷電後檔案要嘛在原處要嘛在新處、不會兩邊都沒有」只在有日誌的檔案系統上成立，文件改正：FAT32／exFAT 上照樣保留所有可能共用資料的名字、認不出來就停，但斷電本身弄丟的檔案救不回來。要不要在資料夾放在這種磁碟上時提醒使用者，記在 BACKLOG `WORK-FAT-DATA-FOLDER-NOTICE`（建議只提醒、不擋，待用戶決定）。不為此改存檔配置。
        - 升級紀錄記下每個建好的資料庫的內容指紋，資料夾裡那份對不上（副本拷到一半）就不搬進去、重新建。
        - 升級補建資料庫的第二個資料夾，在搬出東西之前先記進紀錄；每個資料夾在紀錄還記著它的時候刪，最後才刪紀錄。之前沒有紀錄的資料夾可能藏著原位資料庫的第二個名字，被下一次升級或「釋放空間」清 `staging/` 時刪掉。
        - `config.json` 是符號連結時安裝直接拒絕（紀錄比的是連結本身、拷的是它指到的內容，安裝還會把連結換成檔案）。
        - 刪除紀錄對不上資料夾時，整份紀錄改名搬進 `quarantine/`，不再刪紀錄、也不再把設定檔寫進 trash（會蓋掉 trash 裡同名的東西）。
        - 三種紀錄裡的路徑改成相對、以 `/` 連接的單純名稱（新的 `recorded_path.rs`），任何系統讀起來都一樣：Windows 寫的 `archive\history-vault.db` 在 macOS 是一個名字裡有反斜線的檔案。名稱裡有 `/`、`\`、`:`、NUL 的解不出來，什麼都不動；寫不進紀錄的名稱在寫紀錄之前就停（`archive/` 裡有這種檔名時，「刪除所有資料」會停下並說出檔名）。0.5 的安裝紀錄照它原本的絕對路徑讀（`LegacyJournal`）。紀錄格式的快照（`revision-1.json`）跟著更新，revision 1 還沒發布。
        - 測試：刪除新增 11 個（一個取代原本斷言相反行為的），10 個與改過的一個確認在舊實作下失敗；安裝新增 7 個，6 個確認在舊實作下失敗，7 個舊測試改成照名稱找步驟（設定檔改排第一）；升級新增 5 個，4 個確認在舊實作下失敗；`recorded_path` 3 個；接納總表改兩列、加六列。沒有先紅的三個（發布後兩個名字、紀錄裡的設定檔不是本版蓋章的、列資料夾順序）是寫完程式後補的，各自靠故意改壞確認會抓。故意改壞 31 種，全部抓到（第一次跑 27 種，「不排序」沒被抓到，因為這台機器的列舉順序剛好是對的，補了順序測試；綁定條件再加 4 種）。
      - 第三輪程式的審查（2026-11-15，GPT-6 Pro，15 分鐘；判斷與理由在交接資料夾 `review-a2a3-r3/TRIAGE.md`）：GPT 確認 M1、M3、M4、M7、S3、S4、S5 與資料夾指紋已關閉，另報 4 項必修、1 項小問題。照用戶的 BDFL 準則逐項查證（用戶同日：不要照單全收，沒必要的不修），只修一項：
        - 修了：設定檔不見時的刪除恢復先刪 trash（紀錄屬於這個資料夾的唯一證據）再清鑰匙圈，這之間再當一次機或鑰匙圈出錯，之後每次啟動都被當成「設定檔不見」擋下。現在恢復一開始先把紀錄裡帶版本宣告的空設定檔寫回去，之後跟一般中斷的刪除走同一條路；撤銷途中資料夾裡也一直有擋得住 0.5 的設定檔。測試兩個，先在舊程式上失敗：完成前的三種中斷（重寫設定檔後、刪 trash 後、鑰匙圈出錯）下一次都做完；撤銷途中中斷時設定檔在而且帶宣告，下一次撤銷完成、設定檔是使用者原本那份。
        - 不修，寫進文件的邊界：刪除中斷後、重開之前把資料夾合併進另一份存檔的資料夾而且拷到一半（撤銷會把那份的 `-wal` 配到這份的資料庫旁）；用硬連結複製執行中的資料夾、繼續用原本那份再把它刪掉（清理會刪掉共用的檔案）。都不是使用者或工具會做的事。
        - 不修，把文件的說法改準確：FAT/exFAT 上一個舊 `-wal` 的兩個名字只留一個（要先在安裝中途拷貝資料夾、在拷貝上恢復、恢復時剛好在那次改名斷電；文件本來就建議清 quarantine 前先檢查磁碟）；升級的替換資料夾在建好、記錄之前中斷，會在 `staging/` 留下空的資料庫（不丟資料，「釋放空間」會清）。
    - 量了（2026-11-15 用戶轉來 side agent 的提醒，查證屬實；2026-11-16 量完）：安裝前替每個要換上與被換掉的檔案算內容指紋（第二輪 D1），等於多讀整份存檔；還原、匯入裝好後封存換下的存檔再讀一份；切換加密另外把暫存區裡的安全快照資料夾整個再讀一遍。基準：boxd 4 vCPU／8 GB（頁快取算在 8 GB 內），1440 萬筆造訪（存檔 6.1 GB，搜尋索引等 9.7 GB），v0.5 做的存檔；main 與這條分支輪流各跑兩輪，每一步從同一份資料開始、先清頁快取。秒數（兩輪）：
      - 第一次打開：main 1.17／0.62，這條分支 1.78／0.78（含替舊存檔建新的資料庫）；第二次都在 0.5～1.0。
      - 切換加密：main 1049／1035，這條分支 1012／1044，看不出差別（多讀 46 GB，時間花在重建索引）。
      - 還原：main 422／433，這條分支 444／440，多約 15 秒（3%），多讀 39 GB。
      - 匯出：兩邊都 482～486。
      - 匯入：main 366／368，這條分支 393／394，多約 26 秒（7%），多讀 30 GB。
      - 還原時轉換加密（只有這條分支有）：1617／1630。
      - 記憶體高峰：切換加密、還原時轉換約 2.9～3.0 GB，其他 0.3～0.9 GB。
    - 決定（2026-11-16）：指紋照算。回滾只放回內容完全相同的原檔，靠的就是它；在目標機上多 3～7%，符合效能要求。減少重讀的兩個做法（暫存檔寫入時順便算；換下的存檔用安裝紀錄裡的指紋封存）要改暫存的寫法或快照校驗檔的格式，這個成本下不做。存檔放在慢的外接硬碟時，多讀的 30～46 GB 會多出幾分鐘，到時再量。紀錄在交接資料夾 `maint-bench/results-1116/`。
    - 還要做（發布 v0.6.0 前，同一則提醒的另一半）：還原、匯入期間的進度要有數字。兩版都一樣：還原整段 7 分鐘只顯示「還原中」、匯入 6.5 分鐘只顯示「匯入中」，沒有任何數字在動；還原時轉換加密整整 27 分鐘只有「還原中」。每個階段（驗證副本、複製、轉換、完整性檢查、重建搜尋、算指紋、安裝、封存）要有名字和進度。
      - 基準寫好了（`turso_maintenance::maintenance_at_scale`，一次跑一步：第一次打開、切換加密、還原、搬家檔匯出與匯入、舊格式副本的還原），在 boxd 上 4 核、8 GB 記憶體上限（含頁快取）的機器跑 main 與這個分支各兩輪、交替。第一次跑發現產生測試資料時，搜尋文件是手寫的、沒有「最新造訪時間」，索引建置會略過這種文件，結果索引是空的（建 14.4M 只花 2.9 秒、資料夾 24 KB）：還原、匯入、切換加密都要在暫存區重建這個索引，等於少量了最久的那一段。改成只寫備份會記下的事實（頁面、網址、搜尋詞、造訪），文件與每個 profile 的成員由 app 自己的程式（`conversion::project_pages`）建；索引是空的就直接失敗。用修好的資料重跑中。
    - 還沒在 Windows 上跑過（2026-11-15，用戶轉來 side agent 的提醒，查證屬實）：存檔的當機恢復（還原、匯入、切換加密、刪除所有資料）與舊存檔第一次被這一版打開時的升級，測試只在 macOS（本機完整檢查）與 Linux（CI）跑過；Windows 的 CI 只跑 `vault-platform` 的少數測試，而 Windows 改名、刪檔的規則不同（別的程式開著的檔案通常不能改名或刪除）。每個 Windows 使用者第一次打開 v0.6 都會跑一次升級。`check:platform` 的 Windows 分支現在也跑 `vault-core` 與 `vault-worker` 的全部測試；要在 GitHub 的 Windows runner 上跑（手動觸發 Platform Native），需要把分支推上去。預期「刪除所有資料」的測試會因 `WORK-WRITE-LOCK-WINDOWS` 失敗。發布 v0.6.0 前必須跑過並處理。2026-11-16 跑過了，結果與修正見下面「Windows 上第一次把…全部跑完」。
    - 別的程式開著檔案（2026-11-15，用戶轉來的第三則提醒，查證屬實）：Windows 上防毒、搜尋索引、OneDrive、備份軟體剛好開著檔案又沒給刪除共用時，改名與刪除直接失敗，我們沒有重試；這一版的升級每個 Windows 使用者都會跑一次，Defender 掃到剛建好的資料庫就會失敗。現在存檔操作的改名與刪除（安裝、升級、刪除所有資料、還原的暫存、匯入、舊格式轉換、0.5 沒做完的操作的恢復、「釋放空間」，以及所有經 `durable_io` 的寫入），遇到拒絕存取、共用違規、鎖定違規時再試十次、每次多等 25 ms（約 1.4 秒，SQLite 對同樣錯誤的預算，`durable_io::retry_while_held`；2026-11-16 起在 `vault-fs`）；佔得更久的照舊安全失敗，下次啟動再接著做。索引建立、備份的暫存與診斷紀錄還有幾處直接改名、刪除，沒有等（2026-11-16 起也等，見下一項）。重試本身每個平台都測；Windows 另有一個測試用另一個 handle 開著檔案（不給刪除共用），0.3 秒後放開，改名、覆寫、刪除都要成功，一直不放的要在幾秒內失敗、不能卡住（要推上去在 Windows CI 跑）。CI 的機器通常沒有這些程式，所以發布前還要在開著 Defender 與 OneDrive 的真 Windows 電腦上做一次還原與升級，順便跑一次備份與索引建立（2026-11-16 起那幾處也等），這台 Mac 做不到。
    - 每一處搬動與刪除都等（2026-11-16，用戶轉來 side agent 的提醒，查證屬實；推翻上一項「索引建立、備份的暫存與診斷紀錄先不等，真機上失敗才改」）：語意索引、內建模型、搜尋索引的提交與舊版本、備份的暫存、Insights 的檔案、排程紀錄、診斷，都是剛寫好就被搬或刪，和存檔操作是同一個原因；只包一部分，就多一條「哪些會等」要另外記，v0.5.1 的發布說明草稿也寫成了全部都等。改成：等待搬到新的 `vault-fs` crate（`rename`、`remove_file`、`remove_dir`、`remove_dir_all`、`persist`、`persist_noclobber`，以及給組合步驟用的 `retry_while_held`），`vault-crypto`、`vault-store`、`vault-core`、`agent-history`、`vault-convert-sqlcipher` 搬動或刪除自己的檔案一律經過它，`durable_io` 不再有自己的一份。不等的只有兩種下一輪本來就會再試的清理：tantivy 的垃圾回收（刪不掉的檔案留在清單上，下次再刪；它的原始碼也寫明 Windows 上被映射的檔案本來就刪不掉）與語意索引的 trash（讀取者開著的檔案每輪都等會拖住收集，搬進 trash 那一步還在登記表的鎖裡），兩處的註解寫明原因。順便補上這條分支漏掉的兩處：舊格式切換加密與還原之前清掉擋路的暫存檔（`rekey.rs`、`restore.rs`；v0.5.x 移植時已包）。`vault-platform` 的檔案（macOS 的登入項目與排程、測試用的鑰匙圈檔）不在資料夾裡，Windows 上的排程與登入項目也不是檔案，不包。測試：重試本身每個平台都測；Windows 上另有一個測試開著檔案不給刪除共用，0.3 秒後放開，改名、覆寫、刪除、刪整個資料夾都要成功，一直不放的幾秒內失敗；Windows CI 加跑 `-p vault-fs`。
    - 匯出記憶體測試時好時壞的原因（2026-11-16；推翻當時記進 BACKLOG 的推測「背景的搜尋索引在配置」）：v0.5 分支的完整檢查五次失敗兩次，十萬筆那次的高峰多 0.3～0.6 MiB。在測試的計數配置器裡按執行緒記帳，並記下每次創新高的那筆配置：搜尋索引在高峰時手上是 0；把高峰推上去的是讀取連線，每讀一頁多約 68 KB（約 17 個 4 KiB 的資料庫分頁），連續幾頁後停。存放層每個資料庫有兩條讀取連線，各有自己的分頁快取，一次讀取交給先醒來的那條；量測那次把某頁交給暖機時沒讀過它的連線，這條連線的快取增長就被算成匯出的記憶體。只用一條讀取連線時，負載下 20 次都不再偏高（兩條時 30 次有 5 次偏高、1 次失敗）。改法：測試的子行程設 `PATHKEEP_TEST_STORE_READERS=1`（新的、只在 debug 建置有效的開關，`test_support::store_readers`，接在 `vault::storage_config`），量到的只剩匯出自己的記憶體，門檻不變；用執行緒數確認開關有作用（26 → 21，五個資料庫各少一條）。這條分支還沒有 PR #24（它修好閒置的搜尋索引反覆寫入，那些寫入一直清空快取，快取長不滿），這條分支的檢查沒碰過這個失敗；合併 main 之後就可能碰到，所以開關先接好。
    - 2026-11-16 把 v0.5.0 之後的 main 合併進這條分支（merge，不改寫歷史）：14 個提交，分岔在 2026-11-13 的 `f4e4759e`，包括 PR #24（長讀取不再擋住其他讀取、閒置的搜尋索引不再反覆寫入、跑太久的語句會記名；用戶 11-13 回報的「按繼續建索引之後讀不到新資料」就是它修的）、發布流程的修正、`quinn-udp` 的 RUSTSEC 升級與 JS 依賴更新。版本改成 `0.6.0-dev`（main 發布了 0.5.0，`0.5.0-dev` 排在它前面）；每個衝突怎麼解寫在合併提交。合併後本機完整檢查通過（Rust 160 組、E2E 137 + 9 + 1）。合併前在這條分支上跑的 Windows、macOS 原生測試都是舊程式，合併改到存放層，要再跑一次才算數。合併後在 GitHub 上跑的原生測試（A5，`94266b67`，run 43938314855）：Linux、macOS 全過；Windows 兩個失敗。一個是模型換檔（`WORK-WINDOWS-MODEL-REPLACE`，v0.5.0 就有）；另一個是 `vault_lifecycle` 的改密碼測試，它在存檔開著時把資料夾裡每個檔案直接讀一遍，Windows 上被鎖著的鎖檔讀不了（錯誤 33），和 A4 的 `observation.rs` 同一類，改成也經過 `read_unless_locked`。A4 時它沒跑到：整支測試程式在更早的 panic 就中止了。
    - Windows 上第一次把 `vault-core` 與 `vault-worker` 全部跑完（2026-11-16，GitHub 的 Windows runner 跑了三次：A2、A3，以及 A4，A4 是這一塊加 `vault-fs` 之前的工作樹）：
      - A2 有 524 個失敗，其中 493 個停在寫進磁碟（`545de72a` 修好）。A3 剩 47 個與一次整個程式中止，逐一查過：
      - 跨行程寫入鎖在 Windows 上是每次都報錯的空殼（38 個：刪除所有資料、接續中斷的刪除、v0.3 的啟動修復）。改用標準庫的 `File::try_lock`／`unlock`：Unix 上照舊是 `flock(LOCK_EX|LOCK_NB)`，Windows 上是 `LockFileEx`，和 owner lock、搜尋索引的鎖一樣。Windows 的鎖是強制的，握著時別人讀不到鎖檔；沒有東西讀它，快照、搬家、刪除都不帶它。
      - 搬家檔匯入後，記錄的路徑整段接上（含 `/`），Windows 上變成 `C:\…\raw-snapshots/chrome-safe/checkpoint`，用路徑文字查的帳本就查不到。改成一段一段接；macOS、Linux 不變。
      - 測試自己的寫法：六個測試用 `File::open(資料夾).set_modified` 改資料夾時間，Windows 要用備份語意開資料夾、要有改屬性的權限（移到 `utils::set_folder_modified`，搬家原本就這樣做）；一個測試手寫的刪除紀錄用系統分隔符號接路徑，紀錄一律用 `/`。
      - `check:platform` 的 Windows 分支：測試程式整個中止時（`vault_lifecycle` 回 0xc0000409，輸出全被吞掉），改成一次一個、不截輸出重跑那一個，才看得到當在哪。
      - A4 剩 5 個，都查清楚了：
        - `vault_lifecycle` 中止：兩次 panic 疊在一起。第一次是測試的 observation 在存檔開著時讀資料夾裡每個檔案，owner 的鎖檔與搜尋索引的 `.tantivy-writer.lock` 被握著，Windows 上讀不了（錯誤 33）。第二次：這發生在存放層暫停（`Store::pause()`）期間，暫停握著 workers 的寫鎖，鎖因此中毒；`Fixture` 收尾時 `Store::close()` 對中毒的鎖 `unwrap`，在回溯途中又 panic，行程中止，第一個 panic 的訊息也沒了。修法：observation 只放過被握著的鎖檔（只在 Windows、只認這四個檔名，其他讀不到的檔案照樣失敗，存檔加密的檢查不會在 Windows 上被跳過）；`vault-store` 的 workers 鎖中毒後照常使用（開好之後只有關閉會改這份清單，兩個關閉都不會改到一半），之後的讀寫、暫停、關閉都不再因此 panic。測試先紅：`vault-store/tests/closing.rs` 兩個，修之前一個在下一次寫入時 panic，一個在 macOS 上就重現了行程中止。與 v0.5.1 無關：v0.5 分支沒有這組測試；存放層這個問題 v0.5.0 就有，只在另一個 panic 之後才碰得到。
        - `root_admission` 的 `retention_execution_refuses`（A3 過、A4 沒過）：被拒絕的操作前後，主資料庫的 WAL 清空了、資料庫檔變了。操作第一步就拒絕，什麼都沒寫；是存放層寫完先回覆、再找空檔清 WAL，拍「之前」時還沒清，操作期間清了。普查前先讓存放層靜止（暫停並 TRUNCATE checkpoint，`vault_lifecycle` 的 observation 本來就這樣做）。
        - `after_delete_all_data_the_root_is_a_first_run_again`：測試裝的是 macOS 的排程，「刪除所有資料」找的是這台電腦的，所以只在 macOS 成立（Linux 一樣會失敗，只是沒有 CI 跑過這個測試程式）。改成裝這台電腦的：macOS、Windows 能自己裝（在測試的沙盒裡），刪除後要有移除紀錄；Linux 不能自己裝，就沒有東西可移除。
        - `ai::model_files` 的下載換檔：已知，`WORK-WINDOWS-MODEL-REPLACE`。
        - macOS 的 E2E `upgrade-v05`（A3 過、A4 沒過）：清掉工作階段的金鑰、重新載入後，視窗沒有從鑰匙圈解開存檔，停在要密碼。是產品的競態：視窗載入時只試一次鑰匙圈；這時如果有別的命令正在打開存檔（測試在輪詢 `load_dashboard_snapshot`；平常是載入中的畫面或背景工作），那次開啟沒有金鑰，只能回「需要密碼」，而鑰匙圈解鎖會等它結束、把它的答案當成自己的。改成和輸入密碼一樣，等那次結束後自己用鑰匙圈再試（`session/tests.rs`，先紅）。v0.5.0 也有這個問題。
      - 本機完整檢查（2026-11-16，含以上全部修正）：除了 E2E 每一關都通過；E2E 跑到 `schedule.spec` 時 app 自己結束了，之後 14 個 spec 都連不上（log 裡的「script dev exited with code 143」是監督程式在 app 結束後用 SIGTERM 收掉 Vite）。app 沒有印 panic、沒有當機報告，排程的沙盒只寫檔案、不啟動程式；這個 spec 之前兩次完整檢查都過，同一棵樹重跑 E2E 也全過（137 + 9 + 1），原因沒有查到。監督程式現在會印出 app 的結束碼或訊號（`pathkeep-dev-desktop-bridge.mjs`），再發生時就看得到是當掉、被殺還是自己結束。
    - 審查 A4 修好（同一行程裡，存檔被換掉的過程中有請求把它打開）：切換加密、還原、搬家匯入、舊格式轉換在關閉存檔之前拿工作階段的「維護租約」，新存檔裝上之後才放。期間的開啟請求等著，拿到裝好的新存檔（操作沒換成就打開磁碟上的）；關閉請求（App Lock、閒置結束）也等，關的是新的那個；第二個換存檔的操作直接拒絕。之前開啟請求會在關閉與裝上之間把正在搬動的檔案打開，或在操作還在寫安裝紀錄時就照著它回滾。測試兩個（開啟等到新存檔、關閉等到新存檔再關），五種改壞都被抓到。
  - 第六步進行中（2026-11-15）：
    - 新錯誤碼在介面上說得出來（C14 的一部分）：先派一個 Opus 做唯讀稽核，列出這一版新增的 19 個錯誤碼、各自從哪些指令回到畫面、真實使用者碰不碰得到、現在畫面顯示什麼（結論逐條讀程式核對過）。桌面層的錯誤分類只認得兩個刪除碼，其餘都以英文原文進畫面。修了：
      - 分類改成一張清單加上 `Reason::ALL`（新增的拒絕原因漏列，測試就失敗），並取錯誤鏈裡最先出現的碼。原本照清單順序找：「刪除沒做完」裡包著鑰匙圈錯誤時被分成鑰匙圈錯誤，對話框因此不說刪除停在哪；`archive-installed-keychain-unavailable` 一直被認成 `keychain-unavailable`。兩個測試先紅。
      - 較新版本做的搬家檔：檢查時就說「這個檔案是較新版本的 PathKeep 做的，先到『設定 → 關於』更新」（新碼 `move-file-too-new`：格式或資料庫結構比這一版新；原本是英文的 unsupported bundle format 4）。匯入時才發現的版本宣告問題說同一句。Rust 測試三種（較新格式、較新結構、未知的舊格式仍是 unsupported），先紅；E2E 拿真的匯出檔改成下一個格式。
      - 輸入存檔密碼的畫面只有密碼真的錯才說密碼錯，其他打不開的原因照實說、密碼留在欄位裡。稽核找到：加密存檔少了一個資料庫時，使用者會一直被告知密碼不對。E2E 移走一個資料庫驗。
      - 沒修，稽核與讀程式都判為走不到或不實際：`archive-compatibility-conflict`（等級 1 時走不到）、`archive-wipe-pending`（每個入口都先把刪除做完）、`archive-current-password-required`（設定頁一律帶著已開存檔的金鑰）、`copy-not-listed`（要在對話框開著時從外面刪副本）、`archive-reset`（設定儲存剛好排在刪除後面的競態）。還原對話框對「副本由較新版本做的」不另給一句：已被這一版打開的存檔裡沒有這種副本。選單列在刪除後仍能按「立即備份」、跳出英文的 `archive-uninitialized`，記在 BACKLOG `WORK-WIPE-UNDONE-NOTICE`。打不開時的啟動畫面在 `WORK-ARCHIVE-REFUSAL-SCREEN`。
    - 語意搜尋那個偶爾失敗的端對端測試查清楚了（2026-11-15，完整檢查第二次失敗在「換模型後什麼都不建」：預期 41 個嵌入請求、收到 42）。BACKLOG `WORK-SEMANTIC-SWITCH-WARMING` 的推測不成立，已移除：逐一讀過每個送出嵌入請求的地方，所有讀取（History 與 Ask 的搜尋、相關頁面、相似搜尋、搜尋分組的預熱）都用正在服務的索引的模型（`selected_optional_embedding_runtime` 取 `state.serving`），只有按下「建立索引」排進的建立工作用新選的模型，開工前還會再對一次。多出來的那一個是給舊模型的讀取（剛做的搜尋的相似搜尋、備份後洞察的搜尋分組預熱，或舊索引補進新紀錄的最後一批），符合畫面的承諾「建好之前語意搜尋照舊用 e2e-embed」。錯的是測試：它數所有請求，承諾只關於新模型。改成假服務按模型分開計數：換模型後新模型一個請求都沒收到，建好之後才問新模型；另外直接問後端剛才那個搜尋是誰答的，必須帶「用舊模型的索引」的註記（`previousModel`）。為什麼要加最後這條：把讀取故意改成用新選的模型（`state.chosen.or(state.serving)`），原本的總數、按模型計數都照樣通過，因為新模型的索引是空的，搜尋在送出任何請求之前就悄悄退回關鍵字比對，而關鍵字剛好也找得到那一頁；加上註記的檢查後，同一個改壞的版本失敗在這一行（收到的是 `emptySemanticIndex`）。
    - C12 完成：`formats.json` 多一張 `releases` 表，寫明每個發布過的版本（含預覽版）寫哪一級格式，現在是 0.4.0、0.5.0 都是 0。`scripts/verify-archive-formats.mjs` 接在 `release:check:config`（每次 `bun run check` 都跑）：版本越新、格式等級不得越低（否則從舊版更新的人會被擋在存檔外），表上的版本寫的等級必須已凍結（`released`），這個建置寫的等級不得低於已發布的版本；版本照語意化版本排序（0.10.0 在 0.9.0 之後、預覽版在正式版之前）。Release workflow 加一步 `--releasing <版本>`：這次發布的版本必須在表上、等級等於這個建置寫的、那一級已凍結且寫明是已發布，格式變更沒有做到一半。測試 12 個先寫（紅）再寫程式，六種改壞都被抓到。發布 v0.6.0 時要在 `formats.json` 把 revision 1 改成已發布、凍結快照的雜湊、把 0.6.0 加進 `releases`，不然發布流程會停。
    - C10 完成（2026-11-16，boxd 上的 Ubuntu 24.04，結果在 `archive-compatibility.md`「What is proven」）：用 v0.4.0、v0.5.0 自己的 `.deb` 和這條分支照發布流程建的 unsigned preview（正式發布版身分）。這一版打開兩個舊版做的存檔，蓋上版本宣告、補上兩個 Agent 對話的資料庫，造訪數不變；舊版再開升級過的存檔，桌面程式在讀設定時就停下（`parsing config json`），worker 的指令因為沒有擁有者而失敗，存檔只多了擁有者鎖檔裡的 pid 和 v0.4.0 的 `stronghold-salt.txt`（這一版認得的檔案）；兩個舊版拿到這一版的搬家檔都在檢查時拒絕（`unsupported bundle format 3`），自己的存檔不變。
      - 發布腳本的錯：`release:build` 在 Linux 建完 deb 就失敗，它把 deb 打包工具留在 `.deb` 旁邊的 `deb/PathKeep_…/control.tar.gz` 當成安裝包、在裡面找不到執行檔。照原樣 v0.6.0 的 Linux 發布會停在這裡。改成只把每種套件資料夾直接底下的檔案當安裝包，`scripts/release-build-identity.test.ts` 先紅，再在真的 deb 上驗過。
      - 第一次跑的結果作廢：Linux 的程序名只留 15 個字元，腳本等 `pathkeep-desktop` 結束的 `pgrep -x` 永遠比不到，之後每一步都連到第一步留下的 v0.5.0 擁有者，「這一版沒蓋版本宣告」是 v0.5.0 做的備份。改用完整路徑比對後重跑。
      - v0.5 的資料夾樣本同一台機器上用 v0.5.0 自己的 app 做（`tests/fixtures/v0.5-archive`，做法在它的 README），`upgrade-v05.spec` 用它；機器用完已刪除。
    - 搬家檔不帶安全副本（2026-11-15 從 BACKLOG `WORK-MOVE-FILE-SAFETY-COPIES` 搬上；用戶同日決定；這一塊加了「匯入之前」副本，目的地自己的副本因此被包進去，所以在這一塊修）：
      - 現況：搬家檔把 `raw-snapshots/` 整棵打包，每一份安全副本（各是整份存檔大小）都跟著走；匯入把目的地的 `raw-snapshots/` 整棵換掉，目的地的副本被包進「匯入之前」，不在還原清單上，「釋放空間」刪那一份時一起刪掉。10 萬筆造訪的試跑：存檔 33 MB，搬家檔 374 MB。
      - 安全副本指的就是還原清單列得出來的東西：`raw-snapshots/maintenance/` 底下的每一份，和舊格式（v0.3）留在 `raw-snapshots/<操作>/*.sqlite` 的整份存檔副本。`raw-snapshots/` 其他的是瀏覽器歷史檔的複本（`<profile>/<時間>-<run>/`），照樣帶、照樣換。
      - 匯出：打包時跳過安全副本。匯入：`raw-snapshots/` 不再整個換，改成逐一換掉瀏覽器歷史檔複本的資料夾；這台的安全副本留在原地，「匯入之前」那一份裡不再有別的副本。舊版做的搬家檔帶的副本，每一份放進這台的清單：這台已經有一模一樣的就不再放，同名但內容不同就換一個名字。預覽寫明安全副本不在檔案裡、這台的留著。
      - 資料表：三列安全副本改成「不搬、匯入時保留」，`raw-snapshots` 改成「逐一換掉裡面的東西」。舊格式副本是用檔名找的（某個資料夾裡直接有 `.sqlite` 檔），所以「哪些是副本」的判斷寫在 vault-core 一個地方，打包、匯入、清單都用它。
      - 做了（2026-11-15）：判斷放在 `vault-core/src/migration/safety_copies.rs`（打包時跳過、匯入時決定 `raw-snapshots/` 裡每一項是換、加還是不動）。舊檔案帶的副本和這台已有的同名時，內容一模一樣就不加，不一樣就在暫存區改成下一個沒人用的名字（`name-2`，舊格式的 `old-2.sqlite` 連同它的 `-wal`）。安裝紀錄照舊一項一項記，當機恢復不用改。這台的副本不再算進安裝前的指紋，匯入也少讀這些檔案。三種語言的對話框：匯出說安全副本留在這台電腦；匯入說這台原有的副本維持原樣；0.5 以前的檔案在檢查時多說一句「裡面的副本會加進來」。
      - 測試先寫、先紅（`maintenance/move_copies_tests.rs` 四個，在舊程式上各自失敗在對的斷言）：搬家檔不帶原生與舊格式副本、瀏覽器歷史檔照帶；匯入後這台的副本原地不變、列在清單上，瀏覽器歷史檔換成檔案的，「匯入之前」裡沒有副本；照 0.5 的方式打包的檔案帶副本匯入，同一份只列一次、同名不同內容的改名加進來、只有檔案有的加進來；最後一個檔案放好、還沒發布時當掉，整個退回、`raw-snapshots/` 一位元不差，發布之後當掉，下次啟動做完。vault-core 全部、vault-worker 的 `vault_lifecycle` 都過。E2E：`upgrade-v05.spec` 匯入 v0.5.0 真正做的搬家檔（帶著資料夾裡已有的那份副本），這台的「v0.5 的副本」與「還原之前」都還在原處、只多一份「匯入之前」，裡面沒有副本；`move.spec` 檢查匯出對話框的新句子。原本計畫在 `move.spec` 匯出前先做兩份副本，沒做：同一個資料夾匯出又匯入，舊程式也會讓同名的副本「看起來還在」，分不出新舊行為，能分辨的情境在 `upgrade-v05.spec`。
      - 審查（ChatGPT GPT-6 Pro，2026-11-16；提示詞與回覆在交接資料夾 `review-move-copies/`）：四項加一則低優先，逐項對照程式查過都成立；其中兩項沒照它的修法。
        - 讀不到的資料夾被當成沒有副本（它列必須修）：`holds_old_format_copy` 把任何讀取錯誤當成「不是資料夾」，一次讀取錯誤就讓整個舊格式副本資料夾被當成瀏覽器歷史檔換掉、包進「匯入之前」。改成只有「不存在」算沒有，其他錯誤讓匯出、匯入停下，和刪除所有資料已有的規則一樣。
        - 換下的存檔沒封好就收尾（它列必須修；這一塊之前就有的程式）：封存證明寫不成時錯誤被吞掉、安裝紀錄照刪，沒有證明的副本不在清單上，「釋放空間」的快照那一列會連它一起刪；exFAT / FAT32 上那次改名斷電、留下兩個名字時，收尾當成「那個名字已經有別的副本」，同樣沒封存，備份留在根目錄。它建議把錯誤往外丟、留著紀錄下次重試；不採用：存檔本身壞了的時候，每次啟動都會重試、都失敗，打不開。改成：還原、匯入換下的存檔從有了名字起就是副本，沒有封存證明也列出來，標「無法用來還原」，只在勾選時刪；兩個名字內容相同時照樣做成副本，備份那個名字移進 quarantine（安裝模組處理其他兩名狀態的方式），內容不同才維持原狀。這推翻了之前「封不起來的副本跟快照那一列一起清」的寫法（`keep_as_copy` 的註解、`retention_tests` 的斷言），理由：它違反用戶 11-15 的決定，換下的存檔是列出、可以單獨釋放的副本。
        - 同一個檔案再匯入一次又多一份（它列應該修）：只跟同名的那一份比，不看上次改過名的 `name-2`。改成也跟同一系列的編號名字比。
        - 舊格式副本只比暫存區裡有的那幾個檔（它列應該修）：它建議四個檔（含 `-shm`）連有沒有都要一樣；照這樣，這台列清單時打開過的副本（SQLite 打開就寫一個 `-shm`）會被當成不同、多加一份。改成比資料庫本身：資料庫檔、`-wal`、`-journal`，空的等於沒有，不比 `-shm`；新名字要整組檔名（含 `-shm`）都沒有東西。
        - 沒撞名的副本也整份讀一遍（它列可以不修）：給它的提示詞寫「只有撞名才讀」，是我寫錯了。一起改掉，只讀名字撞上的那幾份。
        - 測試先紅：新增四個、改一個，在審查時的程式上五個都失敗在對的斷言：讀不到的資料夾（`safety_copies` 裡的單元測試，寫法同刪除所有資料那一個）；同一個檔案匯入兩次（舊程式多出 `rekey-other-3`、`other-3.sqlite`）；舊格式副本四種情況（舊程式把只差 `-shm` 的當成不同、把記錄檔不同的當成相同、把新名字放在留下的記錄檔旁邊）；換下的存檔沒封存（改寫 `retention_tests` 的一個：舊程式讓快照那一列多算了它）；兩個名字（舊程式收尾後備份還在根目錄）。修好後這五個和相關的十三個都過，clippy 無警告。
        - `upgrade-v05.spec` 第一次進完整檢查，兩步失敗，都是測試裡寫錯的假設：清掉這次登入的鑰匙之後只換了網址的 `#`，頁面沒有重新載入、歷史頁用快取，不會從鑰匙圈重開（改成重新載入，如同重開 app，並先確認鑰匙圈有那把鑰匙）；以為檔案預覽會寫 0.5.0，實際上 v0.5.0 的搬家檔記的是 0.1.0（vault-core 套件自己的版本，這一版也一樣，記進 BACKLOG `WORK-MOVE-FILE-APP-VERSION`）。
        - 審查時另外想到、沒列進它的報告：`raw-snapshots/` 被換成指到另一顆磁碟的連結時，跨磁碟改名會失敗，還原與匯入發布之後的那一步會讓之後每次啟動都失敗。PathKeep 自己不做這種連結，記進 BACKLOG `WORK-LINKED-SNAPSHOTS-FOLDER`（v0.6.0 發布前）。
        - 封存證明寫不成的副本（2026-11-16，用戶轉來 side agent 的提醒，查證屬實）：上面那一項改成「標無法用來還原」之後，讀取出錯一次（別的程式正佔著檔案、一次讀取失敗），那次還原或匯入就永遠退不回去，當下也不說。這推翻上面那一項的一半：副本照樣列出、只在勾選時刪；但只要設定檔讀得出來，就照樣列在還原清單上，拿它還原時先補寫證明（`snapshot::unsealed_replaced_archive`、`seal_replaced`），再照常驗證、做完整性檢查，讀不到就在那時報錯、什麼都不改。補寫只限這個存檔自己的副本資料夾裡、名字是「還原之前」「匯入之前」的：沒寫完的安全快照可能少檔案，別處的資料夾不是 PathKeep 的。代價：換下到補寫之間若有別的程式改了副本，證明照不出來，還原仍有資料庫完整性檢查。設定檔讀不出來的（換下的是壞掉的存檔）照舊標「無法用來還原」。沒採用 ChatGPT 的「留著安裝紀錄、下次啟動重試」，理由同上：壞掉的存檔會讓每次啟動都失敗。測試先紅：新增的「沒封存的副本由還原補寫」在舊程式上失敗在「列為不能還原」；另兩個防護（不補寫沒寫完的快照、不寫進別處的資料夾）在舊程式上本來就過；`retention_tests` 那一份改成設定檔壞掉的。
        - 封存證明寫不成時當下就說（2026-11-16，用戶轉來 side agent 的第二則提醒，查證屬實）：上一項只做了「之後還能還原」，出錯當下畫面上什麼都沒有（只在記錄檔印一行），而且這份副本在還原清單上和檢查過的一樣顯示成能還原。清單上的「能還原」本來就只是便宜的判斷（設定檔讀得到、主資料庫開頭讀得到、夠大），封存過後才壞掉的副本也一樣要等還原時才發現；差別在沒封存的這份從來沒被檢查過。改成：安裝回報封存失敗的原因（`install::Replaced::unsealed`），還原與匯入的結果帶著它（`previousCopyUnchecked`），完成提示改成警告並寫出原因；副本清單多一個「尚未檢查」（`RecoverySnapshot.unchecked`、`RetentionCopy.unchecked`），還原清單、復原畫面、「釋放空間」都標出來，選了它時說還原前會先檢查、讀不出來存檔保持原樣。從它還原時檢查失敗的錯誤寫成「this safety copy could not be checked」。不採用：每次啟動在背景重新封存（14.4M 的存檔要重讀數 GB，而還原時本來就會先檢查）。測試：E2E 讓 debug 建置在某個檢查點出錯（`PATHKEEP_TEST_FAULTS_DIR`，`fault_inject` 新增；只在 debug 建置有效）：`move.spec` 匯入時封存失敗→完成提示說原因、副本標未檢查；`restore.spec` 從這份副本還原時檢查失敗→不還原、存檔不變；檢查得到之後還原，換下的那份封存失敗→完成提示說原因；再從那份未檢查的副本復原→先檢查、成功、之後兩份都已檢查。Rust：還原與匯入各一個（`safety_copy_tests`）。
        - 警告留到使用者關掉（2026-11-16，用戶轉來 side agent 的第三則提醒，查證屬實）：上一項的警告是一則 20 秒後自己消失、沒有關閉鈕的通知。大存檔的還原、匯入要好幾分鐘（14.4M 次造訪時還原約 7 分鐘、轉換加密約 27 分鐘），使用者多半先去做別的事，回來時已經看不到，之後只剩清單上的「尚未檢查」。改成不會自己消失，左上角有關閉鈕（按鈕名稱是三語的「關閉」，`Toaster` 的 `closeButtonAriaLabel`）；只有這則警告如此，一般的完成提示照舊。E2E：`restore.spec` 等過原本的 20 秒後確認警告還在，按「Close」後消失；`move.spec` 也按掉。`restore.spec` 現在真的做了撤回（之前只確認選項在），會留下兩份「還原之前」，`free-space.spec` 改成只勾最新那份，確認較舊那份和「匯入之前」都還在。
        - 查這件事時發現（2026-11-16）：PathKeep 有四處先用唯讀打開檔案再要系統寫進磁碟（`durable_io::fsync_file_durably`、`install_file_durably`、vault-store 的快照、`agent-history` 自己的金鑰與格式檔）。Windows 的 `FlushFileBuffers` 規定要有寫入權限（微軟文件），沒有就回「拒絕存取」（ReactOS 的 `NtFlushBuffersFile` 照這樣檢查）。照程式推斷，Windows 上每次安裝的暫存（還原、匯入、切換加密、舊格式轉換、這一版第一次打開舊存檔時建新資料庫）、還原的暫存、安全快照、搬家檔匯出、語意索引的建置都會失敗；v0.5.0 已經這樣出貨（同樣的呼叫，用 `git grep v0.5.0` 對過）。改成 Windows 上用可寫入的方式打開，其他系統照舊唯讀。還沒在 Windows 上跑過：`platform-native` 的 Windows 工作會跑存檔測試，要等分支推上 GitHub。v0.5.x 要不要出修正版，記進 BACKLOG `WORK-WINDOWS-FLUSH-V05`，等用戶決定。
  - 跨版本相容的做法定了（2026-11-14；GPT 先出、審過兩輪。第一版列了十二項必須出貨的東西，審查時用一個問題篩過：已經發布出去的 v0.6.0 之後還能不能補上這個能力。不能補的留下，能補的要有具體會丟資料的情境才留）：
    - 存檔只有一個格式版本，寫在 `config.json` 的 `archiveMode` 裡，連同「至少要哪一版才讀得了」「至少要哪一版才改得了」兩個門檻。各資料庫的結構版本仍然只記在它自己的遷移紀錄裡，不抄第二份。
    - v0.6.0 只有兩種結果：打開，或拒絕並說明原因（讀不了、改不了是兩個不同的原因）。不做唯讀模式；門檻欄位留著，以後要加不必改格式。
    - 代價要寫進發布說明：任何一版改了儲存格式之後，舊版打不開那個存檔，不支援退回舊版。這一條待用戶確認。
    - 檢查發生在任何動作之前，包括現在排在讀設定之前的那幾件（接續未完成的刪除、接續未完成的安裝、建資料夾、鑰匙圈、App Lock）；還原、搬移匯入、刪除所有資料除了看來源也要看目的地。
    - 不認得的東西一律拒絕，不當成空的、不重建、不清掉。有資料庫但沒有設定檔的資料夾不算第一次啟動。
    - 改格式時先把新的版本宣告寫進去，再寫第一個新格式的位元組。安裝與刪除的中途紀錄檔換新檔名並帶版本（舊版在讀設定之前就會照舊檔名動手）。刪除所有資料時設定檔留到最後一步才刪，刪完不留任何標記。
    - 新增必要的資料庫（這次是 Agent 對話的兩個）要能在當機後接著做完：建立前先在安裝紀錄檔記下「正要建立、原本不存在」。GPT 的版本在這裡是當機後直接拒絕打開，改掉了。
    - 開發版預設不用正式資料夾，只有發布流程打包的版本才用；這一條排在會寫新格式的程式之前落地。發布檢查要驗打包好的執行檔和 worker 都指向正式資料夾，否則不准發布（不然漏了標記的那一版會讓所有人以為存檔不見了）。
    - 以後加欄位的守門：從實際的序列化型別產生結構描述，和 repo 裡存的那份比對；已發布的版本對應的那份不能改，要改就得升格式版本並寫明舊版讀到會怎樣。另有一張「發布版本對應格式版本」的表，檢查新版的格式版本不低於任何舊版。
    - 發布前用真正的 v0.4.0、v0.5.0 執行檔對 v0.6 寫過的存檔各跑一次。v0.6 那一側要用正式發布版身分的建置（`release:build` 或發布流程的 unsigned preview），開發版不會去開同一個資料夾。
    - 不做：每個資料庫各自的版本宣告、每個寫檔處都要帶的許可、更新程式的安裝前檢查、打包進執行檔的能力清單、開發版的格式指紋、匯出檔的版本標頭。
    - 設計文件與三條修正在交接資料夾（`DESIGN-archive-compatibility.rev2.md`、`DESIGN-amendments.md`）；實作時寫成 `docs/architecture/archive-compatibility.md`，並把規則加進 AGENTS.md 與 `quality-matrix.md`。
  - 方案與盤點放在 repo 外的交接資料夾（`PLAN-vault-store-roles.rev3.md`、`vault-roles-inventory.md`、`my-plan-vault-store-roles.md`）；落地時寫進 `docs/architecture/`。
  - 做法（用戶 2026-11-13）：先由 GPT 讀完所有相關的程式與文件、寫出技術方案與實作路線，審過才寫程式；驗收情境由定設計的人先寫成測試。會影響備份成不成功、資料完不完整的部分用 astra xhigh，其餘用 6.1 sol xhigh。
  - 一併定下：只有 Agent 對話的資料庫壞掉或要更新格式時，復原畫面和存檔更新畫面各說什麼（現在的文字講的是整個存檔打不開、和某一次特定的更新）。
  - 讀先：`docs/architecture/agent-history-product-design.md` §5；`docs/architecture/owner-process.md`、`store-schema.md`、`backup-integrity.md`；`program/quality-matrix.md` 的存檔變更規則。
  - 現在快照、搬家包、at-rest 檢查、改密碼與開關加密、儲存空間用量、刪除所有資料各有一份寫死的清單。先換成一張表（每個資料庫與資料夾：是原始還是可重建、要不要進快照、要不要搬、刪除所有資料時刪不刪），再加 Agent 對話的角色與自己的金鑰標籤。瀏覽紀錄既有資料庫的路徑、金鑰、遷移一個位元組都不能變。
  - 兩個守門測試：刪除所有資料後，資料根目錄裡沒有這張表不認得的東西；at-rest 檢查遇到不認得的檔案就失敗。漏刪某一種資料是這次工作最不能出的錯。
  - 名稱避開 `agent.db`／`Db::Agent`，那是助理自己的對話。

- [ ] **WORK-AH-ARCHIVE-SIZE** — Agent 對話的存檔太大：拿掉讀取模型裡的內容副本、搜尋索引只收對話、工具改格式時不壞資料、大小預算測試與新的估算（v0.6.0；用戶 2026-11-23 同意全部決定與範圍；驗收暫停到這一塊做完）
  - 起因：驗收時啟用流程說 17.3 GB 的對話會變成約 130 GB。估算的係數來自很小的合成資料，本身就錯；但照現在的寫法實際也有約 2.2 倍（Codex 壓縮檔 4.6 倍），三分之二是 `ah_events` 這份沒壓縮的內容副本。量測、選項和決定見 [trade-off](../architecture/agent-archive-size-tradeoff.md)。
  - 讀先：`docs/architecture/agent-archive-size-tradeoff.md`；`agent-history-product-design.md` §2、§6–§8；`archive-compatibility.md`；`research/agent-history/read-model-removal.md`、`window-at-target-size.md`、`preview-growth.md`、`parser-contract.md`；`docs/features/agent-history.md` §3.4、§4。
  - 盤點與方案：Codex（gpt-6.2-astra）2026-11-23 的唯讀盤點，交接資料夾 `merge-1118/ah-events-inventory.report.md`（Claude 抽查過引用的程式位置）。
  - 做法（11-13 的規則）：結構設計先寫、Claude 審過才寫程式；驗收測試由 Claude 這邊先寫，先紅；實作由 Codex 一步一個工作階段；gate 和 E2E 在 boxd。`ah_events` 一直寫到最後一個讀它的地方搬走為止，每搬走一個就在 `read-model-removal.md` 打勾。
  - [x] 驗收測試先寫（紅）：搜尋範圍（四種工具，每一類內容各放一個獨特的字）、工具改格式、大小預算、讀取模型和索引裡找不到工具輸出。（「開發版存檔打開時重建」的測試隨重建一起拿掉，2026-11-24。）全部轉綠（o45、o47 Linux，2026-11-25），標籤和跳過它們的設定都拿掉了，平常的 gate 就會跑。
  - [x] 結構設計：Codex 寫、Claude 審，[設計](../architecture/research/agent-history/content-copy-removal-design.md)。2026-11-24 第 4 階段之後，兩份獨立審查（新的 Codex 工作階段、Opus）加上 Claude 對照程式碼，發現原本第 5–10 階段大約一半已經有現成的或用不到（新的發布協定、搜尋位址編碼、另做的標題比對），改寫成下面較小的步驟 A–E。
  - [x] 改格式的安全網（證據這一側，先做）：只有確定是狀態檔才只留最新一版；解析結果分五種（讀懂、已知可略過、看不懂、格式壞、超過上限），連同「哪些內容算對話」的分類一次定好；讀不懂的紀錄保留、計數、在畫面上說；重建比對原始檔與摘要，不再要求對話 ID 一樣。各階段見下；最後一個驗收測試「新版工具寫的紀錄保留、算成沒讀懂、其餘照常讀」通過（`agent-backup-8-format-notice.spec`；o47 Linux，2026-11-25）。
    - [x] 保留規則（第 1 階段）：E73 逐版記錄格式證明；只有同格式、完整且位元組驗證通過的新快照能取代舊版。
    - [x] 解析契約（第 2 階段）：四種工具逐筆分類，讀不到的紀錄按實數計算，對話文字依原生欄位與來源判定。搜尋範圍留待後續階段切換。
    - [x] 現行格式（第 2b 階段）：補齊 Claude Code 與 Codex 的原生種類，依來源辨認人的輸入；排隊提示按出現次數配對，圖片標記與子代理輸入保留為冷資料。合成格式目錄與唯讀統計測試隨程式交付。
    - [x] 第 2c 階段：CLI 搜尋驗收分別驗證完整與部分解析，指出未讀的原始紀錄；pi 使用者以 `!` 執行的命令歸為使用者文字。
    - [x] 第 2e 階段：整份一筆都讀不懂、也看不出是哪段對話的檔，照原樣存下，提醒「還讀不懂一些 {工具} 檔案的格式」、備註列出檔案、計入照原樣存下的檔案（前端與驗收 E2E 是 Claude 寫的，後端是 Codex 寫的）。E2E 通過：檔案沒被動過、提醒與備註、收起提醒（`agent-backup-8-format-notice.spec`；o24 Linux，2026-11-23）。
    - [x] 第 2d 階段：Codex 合成資料採用 40 份 rollout 的實測位元組比例。大小預算與一般測試共同核對資料類別、每 MiB 紀錄數、行長分位數與壓縮比。
    - [x] 第 3 階段（E75）：重建比對原始檔、修訂與摘要。同一組來源檔一對一換了對話 ID 時，新 ID 沒有標記才複製舊標記，舊 ID 的標記保留（用戶 2026-11-23 同意）。那次備份算「更新」，不算新對話；原對話的撤回資格跟著移到新 ID，先前用過這個 ID 的其他匯入不能再撤回這段對話（這兩點是 Claude 決定的）。後端是 Codex 寫的，Rust 測試通過。
  - [x] 新的讀取模型接上：新安裝與從 0.5 升級都建立目前的基線；開啟較舊的讀取模型時拒絕讀取對話，瀏覽紀錄照常可用。完整 gate 通過（o28 Linux，2026-11-24）：拒絕舊讀取模型、證據檔不變、瀏覽照開的 Rust 測試，從 0.5 升級的 `upgrade-v05.spec`，以及其餘 266 個 E2E。
    - [x] 第 4 階段：初始基線為 1000。發布前每次變更 R 的結構就提高基線，舊基線一律拒絕（走現有的「對話打不開、瀏覽照開」）；發布後改用註冊的遷移。證據庫照常在開啟時遷移。原本做的「開啟時自動重建」只有開發版存檔會遇到，開發版也沒有資料，Claude 建議拿掉、用戶 2026-11-24 同意；被拒絕的開發版存檔可以用現有的「修復對話 → 重建清單」救回（Codex 實測）。後端是 Codex 寫的，前端的拿掉是 Claude 做的。o28 Linux 2026-11-24 通過。
    - [x] 第 4 階段之後，發布前：E74 的通知按備份與工具存一張表；E75 只保留標記複製紀錄和同一筆交易要用的暫存表。已用實際備份重現並修正狀態檔更新後讀不到舊附件的問題（三方審查時 Codex 找到；先寫測試確認會發生）。後端是 Codex 寫的，附件按版本查的索引是 Claude 補的。o28 Linux 2026-11-24 通過。
  - [x] A：超大的 Codex 對話（單一壓縮區塊超過 32 MB）的頁面只留對話文字；工具呼叫顯示名稱和一行摘要，點開才從證據讀；⌘F 找到工具裡的字會先載入再標出來。從這一步開始回報讀取模型不算 `ah_events` 的大小。後端 Codex，閱讀器 Claude。Rust 測試全部通過（o38 Linux，2026-11-24）；E2E 全部通過（271 個，o40 Linux，2026-11-25）。E2E 驗了超大對話的頁面、呼叫的一行摘要、點開才讀的輸出與修改差異、⌘F 找到輸出裡的字（`agent-chats-9b-giant-frame.spec`）。
  - [x] B：每段對話都建文字頁；搜尋索引改從文字頁建（第 4 版，拿掉 `text`、`tool`、`event_id`）；紀錄的搜尋拿掉「工具輸出」；⌘F 改成從頭掃證據檔，100 毫秒內要有進度。交回超大對話裡 ⌘F 第一個結果與掃完的實測時間，由用戶決定 v0.6.0 要不要做「先找對話文字、再掃工具」。後端是 Codex 寫的，紀錄搜尋的畫面是 Claude 改的。Rust 測試通過（o31 Linux，2026-11-24）；E2E 通過：搜尋範圍含 `@archive-size`（pi 用 `!` 執行的指令搜得到、算你說的、打開會標亮）、紀錄的搜尋、對話裡找（`agent-chats-9-search-scope.spec`、`agent-chats-4-search.spec`、`agent-chats-5-find.spec`；o33 Linux，2026-11-24）。⌘F 實測（boxd 4 vCPU release，解壓後 264 MB 的單一對話，o34）：進度 5 微秒內出現；字在開頭 83 毫秒找到，在中間 1.7–1.9 秒，在結尾 3.4–3.5 秒；整份掃完 3.4–3.5 秒；單一或多個壓縮區塊差不多。要不要做「先找對話文字」等用戶決定。
  - [x] B2：⌘F 先找說過的話（你說的、Agent 說的、思考），不論在對話哪裡都立刻出現，再掃備份找工具內容（用戶 2026-11-24 決定 v0.6.0 就做）。後端從 B 建的文字頁先找、再照舊掃；每個結果帶排序位置，前端照位置排、去掉重複、自己編號，目前停在的那一個不因為前面插進新結果而跳走。後端 Codex，前端 Claude。E2E 驗：超大對話結尾那句話馬上找到、工具輸出裡的字掃完才到、編號照順序。Rust 測試全部通過（o38 Linux，2026-11-24）；E2E 全部通過（271 個，o40 Linux，2026-11-25）。E2E 驗了結尾那句話先到、輸出裡的字掃完才到、每處只算一次、編號照位置、目前那一個不跳（`agent-chats-9b-giant-frame.spec`）。在 Mac 上量：說過的話 25–35 毫秒內找到；Linux release 的量測在 E 之後跑。
  - [x] C：解析與事實計算移出讀取模型的寫入；讀取需要的事實（Codex 繼承前段時的用量、子代理的啟動資料）改成有型別的欄位；提示預覽、提示清單和用第一則提示當的標題都改用分類結果（2026-11-24 E2E 發現：Codex 放進來的 AGENTS.md 與環境說明現在會被當成第一則提示，沒有自己標題的 Codex 對話在清單上的標題就變成那段文字）；拿掉修改差異的副本。讀取模型保留三個從工具輸入取的短標籤：子代理的標題（最多 160 字，照樣能當標題搜）、子代理的啟動說明、超大對話裡呼叫的一行摘要（最多 200 字）；內容排除測試把這三個列為例外（用戶 2026-11-24 同意）。Rust 測試全部通過（o38 Linux，2026-11-24）；E2E 全部通過（271 個，o40 Linux，2026-11-25）。事實改成有型別的欄位前後，十種情況的結果逐一相同（`fact_parity`）；Codex 對話不再拿 AGENTS.md 當第一則提示或標題，重開與從證據重建後也一樣（`chat_screens.rs` 的 `classified_prompt_names_the_chat_after_reopen_and_rebuild`）。
  - [x] D：其餘讀 `ah_events` 的地方（事件分頁、匯出、世代、驗證、資料夾觀察、救回）；語意搜尋、問 AI、MCP 的搜尋改從文字頁；MCP 讀單一段對話照舊給完整內容，工具的部分當場從證據讀。Rust 測試全部通過（o38 Linux，2026-11-24）；E2E 全部通過（271 個，o40 Linux，2026-11-25）。四種工具的對話（含超大對話）用四種格式匯出，改前改後位元組相同（`export_parity`）；語意搜尋、問 AI、MCP、修復的 E2E 通過（`agent-ai-*`、`repair-*`）。
  - [x] E：刪掉 `ah_events` 與舊的寫入、提高基線；大小預算與內容排除測試轉綠，用同一個產生器重新校正估算；用 2026-11-23 那兩份真實樣本再量一次（只看總數）。基線 1005。一次備份裡每段對話只發布一次，成員確定了就發布，所以第一次備份照樣邊備份邊出現在列表上。空頁不還給磁碟：Turso 0.8.3 的自動回收還是實驗功能，開了之後沒開的版本只能唯讀打開；改由下一次備份重用，20 次追加測過不會累積。大小預算照用戶 2026-11-25 選的「拆開量」：上限比的是實際內容（頁數減空頁），另外檢查檔案不超過實際內容加上單次備份最多釋放的頁。Linux release（o43）：Claude Code 的讀取模型是原文的 0.2325 倍（加密 0.2354 倍），上限 0.24 倍；啟用預覽的係數換成 Linux 實測，留出的那組種子誤差 −0.28% 到 +2.52%；⌘F 說過的話不論在哪裡 35–37 毫秒找到。真實樣本（只看總數）：Claude Code 0.47 倍（原本 2.18 倍）、Codex 0.89 倍（原本 4.59 倍），空頁幾乎沒有，Claude Code 備份 70 秒（原本 100 秒）。後端和它的測試是 Codex 寫的；係數換成 Linux 的值、設計文件裡的真實樣本數字、拿掉驗收標籤是 Claude 做的。完整 gate 通過（o48 Linux，2026-11-25）；打開驗收標籤的 E2E 也通過（o45 全部 280 個，o47 Agent 專案 150 個）。
  - [ ] Linux 完整 E2E 通過；重建驗收用的 app，接著驗收。 Linux 完整 E2E 已通過（o48，2026-11-25）；驗收用的 app 已用同一版重建（2026-11-25）；剩用戶驗收。
  - 驗收時用戶回報的問題（2026-11-25 起）：
    - [x] 第一次備份 Agent 對話跑了兩個多小時還越來越慢（1,131 段對話、7,797 個子代理、約 15 GB、加密）。根因：每個檔發布時找子代理啟動資料的查詢，Turso 從整份存檔的摘要和呼叫開始規劃，等於每個檔讀一次整份存檔。改成從這次發布的列開始，同一筆交易裡另外四個同樣規劃的查詢一起改；結果不變。Claude 在實際那次備份上取樣找到位置，Codex 證明查詢計畫並寫修正。
    - [x] Codex 桌面版一個資料夾顯示 620 h 工作時間，Codex 自己記的約 14 h。根因：下一個任務開頭那兩筆頁面資訊被當成工作，把已經結束的上一輪拉長到隔天；Codex 記的結束時間與時長也沒用。後端是 Codex 寫的。E2E 通過（`agent-insights-5-idle-days.spec`）。
    - [x] 洞察的數字逐一查過每種工具和相鄰的問題（用戶 2026-11-25：「查。另外讓 subagent 也確認一下我們支持的其他類型的 agent……也不要只看這部分，看相鄰的所有問題。」）。子代理在真實資料上只看結構、只回數字。四項修正，規則都先在真實資料的副本上算過再交給 Codex 寫，Claude 審過、剪掉多做的部分後合併：
      - 複製來的內容只算一次：Codex 子代理帶 `subagent_history_start_ordinal` 的、Pi 帶 `parentSession` 的分支、Claude Code 續接時重寫進同一個檔的列、複製到別的工作階段底下的子代理檔。
      - 價格逐則回應算：Claude 的 fast、只在美國推論、1 小時快取寫入、顧問用自己的模型；Codex 的 priority 與超過 272K 的長上下文。價目表 `standard-2026-11-26`。
      - Codex 分支開頭複製的那段只算在原對話（真實資料：根分支 7.87 億、子代理分支 27.77 億 token 原本重算）。閱讀器照樣顯示複製的那段，那一輪的時間照原對話記的。
      - 一輪的時間只算 Agent 真的在做事的那幾段：喚醒之間的空檔、等你回答或批准修改檔案的時間不算；Claude Code CLI 每一圈的時長各算一次。真實資料副本上 Claude Code 的分開加總 1,478 h → 932 h，最長一段 134 h → 13 h，沒有一天到 24 h。
      - Rust 測試先紅後綠；E2E 通過（`agent-insights-6-work-stretches.spec`、`agent-insights-7-copies-and-prices.spec`；o57 Linux，2026-11-26，完整 gate 與 292 個 E2E）。後端換回這些修正之前的版本，閒置日、兩個工作時段、複製三個 spec 都紅（o58：167 h 對 25 min、約 170 h 對 11 min、108 s 對 480 s、約 51.8 h 對 20 min）。計價那個 spec 在計價修正前後都先在「有紀錄時長的對話數」上失敗（o58、o59），沒走到價錢，所以計價的先紅只有 Rust 測試證明；E2E 的價錢是畫面上的金額直接對資料算出的總和。
    - [ ] 驗收用的 app 用這些修正重建（`app-1126`，2026-11-26；照用戶 2026-11-26 四個回答改完後再重建一次，`app-1126b`；最後審查的修正與完整檢查通過後再重建一次，`app-1127`，2026-11-28；帶 rc.2、rc.3 重驗的修正再重建一次，`app-1130`，2026-11-30）；等用戶驗收。
    - [x] 用戶 2026-11-26 對四個問題的回答，照這些做：
      - [x] 一輪進行中追加的訊息不算新的一輪（用戶：「不算」）。推翻 §1.4「Codex 追加的訊息自成一輪」。Claude 定：那則訊息仍算用戶送的，算進「你在場的時間」；Claude Code 的 `queued_command` 訊息同樣處理。 E2E 通過（`agent-insights-8-turns-and-presence.spec`、`agent-insights-5-idle-days.spec`；o70、o71 Linux，2026-11-26：o70 是完整 gate，E2E 第一節的真視窗測試偶發失敗、其餘沒跑，o71 在同一棵樹重跑整套 E2E，300 過、1 略過）。
      - [x] `codex exec`、`claude -p` 這類程式啟動的執行照算（用戶：「應該要算。如果我們能知道是那個 agent session 調用的話，可以當作 subagent 來處理，但這可能不好查。當成獨立 session 也行。」）。能確定是哪個工作階段啟動的就當它的 subagent，否則是獨立的對話。Claude 定：程式送的提示不算「你在場的時間」，有沒有找到啟動者都一樣。先在真實資料副本上量能不能確定啟動者。 v0.6.0 都當獨立的對話：程式送的訊息不算你的，工作時間與 token 照算；連回啟動它的對話記在 BACKLOG `WORK-AH-PROGRAM-RUN-LINKS`。E2E 通過（`agent-insights-8-turns-and-presence.spec`；o71）。
      - [x] subagent 的時間算進 Agent 工作時間（用戶：「要」）。範圍比原問題（Codex 桌面版 subagent 在主任務結束後的 14.2 h）大，先在真實資料副本上算出會增加多少、「分開加總」怎麼算 subagent，給用戶看過再交給 Codex。§1.4 與核心庫文件裡「subagent 的時間已經在這一輪裡」要改，附取捨說明。用戶 2026-11-26 補充：subagent 是同一個工作階段在工作，一定要算；「一個小時中 10 個人在工作，被算成 10 個小時工時，聽起來也不奇怪」，但擔心「現實生活過了 10 小時，360 個 subagent 導致顯示的 agent 工時高達 360 小時」，問要不要兩種顯示方式。Claude 定：兩個數字照舊都在那一格（大數字按時鐘算，下面那行加起來算），不做切換；「分開加總」每個 subagent 各算一個 Agent。文案用戶 2026-11-26 同意（「ok」）：這個量叫「總工時／总工时／Agent-hours」，下面那行只寫「總工時 {x}」，「平均同時幾個」移進 ⓘ 用完整句子說；圖例「Agent 工作時間（同一時間只算一次）／總工時（每個 Agent 各算）」；主標「Agent 工作時間」不改。跟 subagent 時間一起換，§1.5、§2.2 一起改。 取捨見 `docs/design/agent-work-time-tradeoff.md`；資訊面板、最長的對話、閱讀器的子代理那列也顯示總工時。E2E 通過（`agent-insights-10-subagent-time.spec`、`agent-insights-7-copies-and-prices.spec`；o71）。
      - [x] Cowork 的對話照工作階段選的資料夾歸專案（用戶 2026-11-26：「cowork 那個我覺得你推薦的方法還不錯。」）。選了一個資料夾照一般規則歸；選了兩個以上時，剛好一個是 git repo 就歸到它，否則歸到第一個選的，並對這幾個資料夾給「在同一個 Cowork 空間一起用」的建議；沒選的歸零散資料夾。讀已經備份的工作階段設定檔，不必改備份。 E2E 通過（`agent-insights-9-cowork.spec`；o71）。
      - [x] 「你在場的時間」加上讀回應的時間：Agent 做完一段停下來，你在 15 分鐘內在同一段對話回覆，中間這段算進去（§1.6）。E2E 通過（`agent-insights-8-turns-and-presence.spec`；o71）。
  - 只記錄、不做：方案裡其他新的極端情況，見 BACKLOG `WORK-AH-ARCHIVE-SIZE-EDGES`。`ah_sessions` 和旁邊約十張只記中繼資料的表這次不改（沒有對話內容，大小預算本來就算進去；Claude 建議、用戶 2026-11-24 同意）。

- [x] **WORK-AH-READ-MODEL** — Agent 對話的讀取模型與查詢：對話摘要、大綱、每一輪的事實、專案歸類；清單、閱讀器、搜尋、洞察要的查詢（v0.6.0；2026-11-14 從 BACKLOG 搬上）（o16 Linux，2026-11-23：清單、閱讀器、搜尋、專案、洞察的 E2E 通過，見第 4 組第一項；還開著的原因也寫在那裡。）
  - 做法（用戶 2026-11-13）：先由 GPT 讀完所有相關的程式與文件、寫出技術方案與實作路線，審過才寫程式；驗收情境由定設計的人先寫成測試。會影響備份成不成功、資料完不完整的部分用 astra xhigh，其餘用 6.1 sol xhigh。
  - 開工時一併做 `WORK-AH-REVIEW-FOLLOWUPS` 的項目（用戶 2026-11-13）。
  - 讀先：`docs/architecture/agent-history-product-design.md` §3（專案與區塊）、§6–§9；`docs/features/agent-history.md` 第一部分每個數字的定義；`docs/architecture/research/agent-history/` 各工具的用量與時間紀錄方式。
  - 換掉逐事件的表：內容不再存第二、第三份，閱讀器、搜尋摘要、對話內搜尋都從原始分塊讀。先在 4 核 8 GB 的機器上量視窗讀取與全文 regex，達不到 100 ms 回饋就用設計文件寫的退路。
  - 每個工具的用量與時間規則各自有測試（Claude Code 同一個回應的用量只算一次、Codex 的累計值取差、複製或繼承來的紀錄不重算）。沒有用量紀錄的對話不算成 0。
  - 清單用排序鍵翻頁，備份進行中不失效；搜尋串流、不設上限、備份進行中照樣回答；專案歸類只在確定時自動，其餘是建議。專案、資料夾歸屬與釘選區塊是使用者的資料，跟對話的星號放在一起。

- [x] **WORK-AH-EVIDENCE-FORMAT** — Agent 對話核心庫在第一次發布前要定下來的存檔格式：對話與來源分開、備份時多記的事實、保留規則與 4 MiB 壓縮分塊、使用者自己的資料（星號、封存、垃圾桶、標題）、不加密模式。
  - 讀先：`docs/architecture/agent-history-product-design.md` 的 §1–§4、§6（分塊那兩條）與「Clauses this amends」；`docs/architecture/agent-history-core.md`；`docs/architecture/research/agent-history/` 裡對應工具的那一份；`program/quality-matrix.md`。
  - 這一塊不做單段對話的永久刪除（用戶 2026-11-13：先用封存和垃圾桶），也不把 Continue、Cline、Roo Code 開給產品（同日）；它們的 adapter 留在核心庫，只做到能在新格式下通過既有測試。
  - 範圍只在 `src-tauri/crates/agent-history`。`vault-store`、`vault-core`、前端都不動；併進 PathKeep 存檔是 `WORK-VAULT-STORE-ROLES`。既有的逐事件投影（`ah_sessions`／`ah_events`）這一塊只做到能跟新格式一起運作，換掉它是 `WORK-AH-READ-MODEL`。
  - 第一步先量：經過加密的 Turso 讀寫 1 MiB 與 4 MiB 的 blob 要多久，量完才定分塊大小（設計文件 §6 寫了退路）。
  - 驗收情境先寫成 CLI E2E（先紅後綠），由定設計的人寫，不由實作的人寫：
    - 移到垃圾桶的對話和它的 subagent 不出現在清單和搜尋裡，備份照常；放回之後跟原來一樣（星號、標題、封存都在）。
    - 工具把檔案搬到別處、或同一段對話出現在第二個根目錄，星號和封存還在同一段對話上。
    - 讀不到的根目錄不算「檔案不見了」；檔案真的不見才算「只剩 PathKeep 有」。
    - 被下一版完整包含的舊版本仍然能逐位元組匯出；同一個檔案追加十次、每次都備份，存檔裡的分塊數跟只備份最後那一版一樣。
    - Claude Code 的 subagent 檔不再和父對話共用同一個身分，也不再因為父對話的連結而被標成不完整。
    - Codex 還原（revert）後的第二份 rollout 和原本那份是同一段對話；`thread_history_N.sqlite` 不備份；狀態資料庫只留最新一份。
    - 讀 `.git` 只讀設計文件列的那幾個檔、不跟隨符號連結、遠端網址去掉帳密；關掉設定就完全不讀。

- [x] **WORK-SPACES-SHELL** — 把外框改成「每種資料類型一個空間」，瀏覽紀錄的頁面搬到 `#/browsing/…`。這一塊做完，app 仍然只有瀏覽紀錄一種資料，但外框已經能放第二種。
  - 讀先：`docs/design/data-spaces-tradeoff.md`、`docs/features/data-spaces.md`；`docs/design/` 核心四份；`program/quality-matrix.md`、`project-e2e` 相關的 `tests/e2e/` 與 `playwright.config.ts`。
  - 做：資料類型的登記表（導航列、路由、⌘K、備份頁、色相都從它來）；切換鈕與選單；`#/<空間>/<頁面>` 路由與舊路徑全面改掉；每個空間的色相 token 與固定的分類色（用對比檢查定值）；⌘1…9／Ctrl+1…9；切換動畫；語言鈕移出導航列；背景任務指示器的位置（內容在 `WORK-AH-APP-SURFACE` 接上之前先顯示既有的工作）。
  - 三語文案一起交付；既有 E2E 全部跟著新路徑改，並且在新路徑下全數通過。切換空間要有第二個真的空間才驗得了（不做假的空間來測）：切換鈕、快捷鍵、動畫的 E2E 情境（含減少動態效果）在 Agent 空間有第一個真的頁面時補上，那之前這幾樣不算驗過。
  - 設定側欄的「資料類型」分組、設定項目的搬移和新手引導的新步驟不在這一塊。用戶 2026-11-13 都同意了（`data-spaces-tradeoff.md` §5 後面的表），它們跟第二種類型一起才有意義，在 `WORK-AH-SCREENS` 做。
  - 這一塊結束時 app 只有瀏覽紀錄一個空間，下面幾樣照規格做、但要等有第二個空間或後面的 block 才完整：
    - 切換選單的「保存其他類型的資料」只在還有沒開的類型時出現，所以這一塊結束時看不到它。
    - 背景任務指示器的「打開背景任務」先到現在放工作清單的「設定 › 背景工作」；`#/tasks` 頁在 `WORK-AH-SCREENS` 做，做好時改過去。
    - 導航列和 ⌘K 上瀏覽紀錄的清單頁改叫「紀錄」（中文；英文仍是 History），頁面自己的標題一起改。
  - 收工時照 trade-off 文件 §5 逐條改寫 `ux-principles.md`、`screens-and-nav.md`、`ui-review-guardrails.md`、`design-tokens.md`，並在 trade-off 文件 §6 記下落地情況。

  - 完成（2026-11-14）。落地情況、跟設計不完全一樣和還不完整的地方記在 `data-spaces-tradeoff.md` §6；四份設計文件已照 §5 改寫。切換空間的 E2E 等 Agent 空間有第一個真的頁面時補。

- [x] **WORK-SEMANTIC-UPDATE-CONSISTENCY** — 第一輪完成原始進度計量、固定續跑範圍與階段呈現（2026-11-14）。
  - 讀先：[第一輪方案](../architecture/research/2026-11-semantic-progress-round1.md)、[證據複核](../architecture/research/2026-11-semantic-progress-audit.md)、`semantic-index-control.md`、`embedding-text.md`、`docs/features/intelligence.md` §1、`docs/design/` 核心四份、`program/quality-matrix.md`。
  - 使用者要求：整輪修復完成前不運行測試；新問題先記錄、下一輪依正常流程確認根因和方案。禁止改依賴。舊大範圍草案已封存，不能引用其通過結果當成本輪驗證。
  - 完整 `bun run check` 通過：151 個前端測試、Rust workspace／bridge／release checks、136 個 E2E 全過，無略過或 flaky；兩份鎖檔未變。新增案例證明 4 新增／160 更新、雙畫面進度，以及暫停期間備份的造訪留下一次處理。證據：[verification.json](../../artifacts/investigations/2026-11-14-semantic-progress-round1/verification.json)。其他線索留 `WORK-SEMANTIC-FOLLOWUP-AUDIT`，未在本輪修復。

- [x] **WORK-SEMANTIC-PROGRESS-DIAGNOSIS** — 調查使用者截圖的「644 / 94」，交付原因、證據與長期修復提案（2026-11-13；未改產品程式）。
  - 讀先：`docs/architecture/semantic-index-control.md`、`embedding-text.md`、`docs/features/intelligence.md` §1、`docs/design/` 核心四份、`program/quality-matrix.md`；candidate／backfill／cursor／generation 與兩個進度畫面的實作及測試。
  - 已安裝 app 的唯讀 owner IPC：任務 467 最後為 4,111／94（856 新增、3,255 更新）；任務 466 為 102,368／86,882（15,486 更新）。分母只數缺列，分子也數更新與修補；增量續跑重新讀上限卻保留舊分母，真實映射中有 762 筆超出任務 467 原上限。
  - 原方法最小重現也確認：id-only 映射去重略過既有造訪的新 key，provenance 已更新但搜尋仍指向舊向量，普通增量重跑也不會修好。既有 E2E 同時新增造訪，遮住了舊造訪未改映射的問題。Radix 重現接到 685 而改成不確定狀態，CSS 字串成為 `translateX(--585%)`。
  - 提案：[調查與修復設計](../architecture/research/2026-11-semantic-progress.md)。固定 manifest、分階段同單位進度、來源變更交接、正確映射冪等條件與舊資料核對；沒有先改 accepted contract。原始 metadata 與重現結果在 `artifacts/investigations/2026-11-13-semantic-progress/`。本輪沒有 E2E／完整 gate 或新增效能結論；實作列入 BACKLOG `WORK-SEMANTIC-UPDATE-CONSISTENCY`。

- [x] **WORK-WINDOW-FRAME-EVERY-SCREEN** — Windows、Linux 上，主畫面以外沒有視窗按鈕，也拖不動（2026-11-13 交接報告，讀程式碼得出；v0.4.0 起就是這樣）
  - 讀先：`docs/design/back-forward-window-frame-tradeoff.md`、`screens-and-nav.md` §導航、`ui-review-guardrails.md`、`program/quality-matrix.md` Honest Boundaries；Tauri 2.12.5 `drag.js`、tao 0.37.2 的無標題列視窗。
  - 根因（與 Codex astra 各自調查，結論一致）：「視窗沒有系統標題列」在程式碼裡只對 macOS 成立。2026-10-13 關掉 Windows、Linux 的標題列時，只把按鈕放進存檔打開後才掛上的 `AppFrame`；拖動標記（`drag-region.ts`）仍以為那兩個平台有標題列。同一個原因造成四件事：
    - 主畫面以外的畫面沒有按鈕，也拖不動；
    - 主畫面按鈕旁那條拖不動，雙擊不會最大化；
    - 對話框開著時按鈕被蓋住；
    - macOS 的新手引導，面板外圍的邊拖不動。
  - 2026-07-02 為了同一件事把 macOS 的拖動條移到 app 的根，2026-10-04 改用 shadcn 重做前端時又拿掉了。
  - 為什麼沒測到：E2E 在 dev bridge 的瀏覽器頁面裡跑，那裡不是桌面視窗，沒有一個平台的外框出現過。
  - 修正：
    - 外框由一個答案決定（`runtime.ts` 的 `windowFrame`）。
    - 按鈕在 app 的根畫一次，在所有錯誤邊界之外（`src/app/window-chrome/`）。session 的 providers 外面多一層錯誤邊界，照結構，它們渲染失敗時按鈕也還在；沒有實際跑出錯誤畫面看過。
    - 按鈕疊在遮罩之上，對話框開著時照樣能按，不關對話框，也不搶焦點。
    - 主畫面與新手引導共用面板上方的邊距規則。
    - 視窗底層在三個平台都標拖動；面板內的拖動標記維持只在 macOS（設計文件寫明理由）。
  - E2E 先寫，在只加了 `windowFrame` 的程式碼上跑紅：
    - `first-run-window.spec.ts`：新手引導（Linux、Windows）、啟動中、啟動失敗、macOS 新手引導的拖動。
    - `window-frame.spec.ts`：主畫面、指令面板開著、App Lock、macOS 的拖動。
    - 兩個 spec 都在最小視窗下跑，dev bridge 的頁面代表某個平台的桌面視窗。
    - 舊碼上，檢查缺失的那些都紅，原因都對；防既有行為的（主畫面有按鈕、macOS 主畫面與 App Lock 能拖）本來就綠。修好後全綠。
    - 最後一次 `bun run check` 通過，結果如下：
      - 前端 151 個測試、Rust 全部；
      - E2E 主設定 131 過、1 略過。略過的是真視窗那個 spec，這台 Mac 跑不了，所以本機的 gate 沒有跑到它；
      - backup-integrity 9 + 1，沒有 flaky。
    - 前一次 gate 失敗在 `vault-crypto` 的 `the_block_cache_bounds_memory`，當時機器負載 27–32。這個測試量的是常駐記憶體，就是 BACKLOG 的 `WORK-FLAKY-BLOCK-CACHE-RSS`。單獨重跑過了，整套重跑也過了。
  - 真視窗的 E2E：`first-run-native-window.spec.ts`。
    - 它用 xdotool 操作 E2E 本來就開著的真 WebKitGTK 視窗，在新手引導上點三顆按鈕、拖動、雙擊，最後按關閉，看 app 結束並重啟。視窗管理員用 mutter，沒有就由它啟動。
    - 只在 Linux 跑。CI 裝了 mutter、xdotool、wmctrl，並設 `PATHKEEP_E2E_NATIVE_WINDOW=required`，缺工具就失敗；其他地方缺工具就略過，這台 Mac 上也是略過。
    - 它排在最前面的 first-run 專案。真視窗的檢查最可能出事，排在前面，壞了就最先看到，可以馬上重跑。
    - 按壓都按住 60 ms，每一步先把視窗重設到已知狀態，結果用輪詢等，不靠固定的等待。
    - 在 boxd 上照 CI 的方式跑過：舊排法到 restart 專案 125 過、1 個本來就略過；新排法的 first-run 專案 6 個全過；對修前的前端跑，它等了 90 秒最大化都沒發生，失敗。
    - 穩定度：另開一台照 CI 裝好的機器，4 顆 CPU 全被 `stress-ng` 佔滿，連跑 20 次（每次都含關閉與重啟），20 次全過，每次 7.0–7.9 秒。GitHub Actions 還沒跑過它，推上去的第一次才算數。
  - Linux 實機（boxd，Ubuntu 24.04；xdotool 送真的輸入；X11 的 xfwm4、GNOME 46 的 X11 與 Wayland 三種環境）：
    - 修之前，新手引導與 App Lock 沒有按鈕、拖不動；主畫面那條拖不動，雙擊沒反應；對話框開著時按最小化沒反應。
    - 修好之後，三種環境下，新手引導、主畫面、App Lock 的三顆按鈕都有效，拖動、雙擊最大化與還原、邊緣縮放也有效；對話框開著時也能最小化；按關閉，app 結束。
    - GNOME Wayland 上沒有多出系統或 GTK 的標題列。
    - xfwm4 上，在拖動區輕點一下，視窗會黏著指標走。這是 Tauri 拖動方式的老問題，修之前導航列就這樣，GNOME 不會；記 BACKLOG `WORK-DRAG-ON-MOVE`。
    - 證據：`artifacts/investigations/2026-11-14-window-frame/`。
    - KDE、Windows 沒有看過。macOS 只在瀏覽器代身上看過：這台 Mac 沒給 Claude 螢幕錄製與輔助使用的權限。
  - 調查中看到、與這次無關的，記在 BACKLOG：`WORK-WAYLAND-UNDECORATED`（剩 KDE）、`WORK-DRAG-ON-MOVE`、`WORK-SCHEMA-UPDATE-QUIT`、`WORK-STATUS-SCREEN-OVERFLOW`、`WORK-E2E-WINDOW-FRAME-DEFAULT`、`WORK-NATIVE-WINDOW-CHECK`（剩 macOS、Windows）、`WORK-WINDOW-INACTIVE-LOOK`、`WORK-UI-SMALL-FINDINGS-2026-11-14`。
- [x] **WORK-SCHEMA-UPDATE-KILL-TEST** — 存檔更新途中被結束，存檔會不會壞（`WORK-SCHEMA-UPDATE-QUIT` 的資料安全部分；外框修好後，Windows、Linux 的更新畫面也有了關閉鈕）
  - 讀先：`vault-store/src/migration.rs`、`store_schema/backup_identity.rs`（第 15 版）、`store_schema/intelligence_lineage.rs`、ADR-012 的 kill -9 條件、`vault-search/tests/crash.rs`（子程序 + SIGKILL 的寫法）。
  - 更新在 app 程序裡跑；按關閉時程序直接結束，對資料庫來說與 kill -9 相同。
  - `store_schema/tests/killed_upgrade.rs`：用只有第 1 版的 registry 建出 v0.4.0 的存檔（10 萬筆造訪、10 萬筆 embedding），子程序跑真的 migration，停在指定位置宣告後被 SIGKILL。不靠猜時間，每次都在同一個位置：
    - Archive 第 15 版第 2 批寫到一半、第 2 批剛提交；
    - Intelligence 第 2 版設定做到一半（表已改名，版本未記）、第 1 批剛提交、第 2 批寫到一半（未提交的資料已大量寫進磁碟上的 WAL，未加密時約 33 MB；測試在 kill 前確認 WAL 不是空的）。
    - 同一個存檔連續經過這五次，每次重開檢查從哪一批接著做；最後一次打開後，每個資料庫的每張表與 schema 都與沒被打斷的更新逐列相同，`integrity_check` 為 ok，再開一次什麼都不做。未加密、加密各一個測試，各約 16 秒。
  - 證明抓得到錯（暫時改壞、跑紅、改回，沒有提交）：版本標記與結構變更分開提交 → 下次打開時 `no such table: ai_embedding_upgrade`，存檔打不開；第 15 版的進度只放在記憶體 → 重開後從第 1 批重做，回報的進度變成 150000 等。
  - 單一長語句執行到一半被殺（大存檔上建到一半的索引）沒有可以停住的點，gate 裡由交易寫到一半的那幾刀代表；另加手動跑的 `killed_at_moments_nobody_chose`（`#[ignore]`）：100 萬筆造訪的 v1 存檔，在更新提交第一批連結之前的時間裡平均分布地 kill，每刀先讀出存檔走到第幾版（只認得第 1 版的 registry 會回報 `SchemaTooNew.found`），再做完更新逐表比對。macOS 未加密 10 刀：9 刀在第 5 版建唯一索引途中、1 刀在第 4 版刪索引；Linux（boxd，x86_64）未加密 20 刀：19 刀在建索引途中、1 刀在第 15 版第一批；加密 10 刀：9 刀在建索引途中、1 刀在第 15 版。全部重開後逐列相同、完整性檢查 ok。
  - Linux 上 gate 的兩個測試連跑三次都過（各約 33 秒，含 WAL 不是空的檢查）。Windows 沒有跑過；斷電（寫到磁碟的順序）不在範圍內。
  - 要不要在更新途中先問，留給用戶（`WORK-SCHEMA-UPDATE-QUIT`）。
  - `bun run check`：E2E 之前的每一步都過（前端、build、全部 Rust 測試含這兩個、release check）。E2E 卡在 `insights.spec.ts:628`，還沒打開 app 就失敗：它的 fixture 用 `Date.now()` 產生，那個時段（UTC 11-15 00:30–10:30）不管什麼程式碼都會失敗（`WORK-E2E-SEARCH-TOPIC-BY-NOW`）。`--grep-invert` 排除不了，因為依賴它的 project 會把它整個跑一遍。本機暫時把那一個標成 `fixme`（沒有提交）重跑：130 過、2 略過（它，和只在 Linux 跑的真視窗 spec），backup-integrity 9 + 1 過。
- [x] **WORK-SCHEMA-UPDATE-QUIT** — 存檔更新途中結束 PathKeep，先問（用戶 2026-11-15：「要」）
  - 讀先：`desktop_integration/quit.rs`、`vault-worker/src/foreground_work.rs`、`vault-store/src/migration.rs`、`vault-core/src/vault/upgrade.rs`、`quit-during-work.spec.ts`。
  - 以前：開存檔時跑的 schema 更新沒登記成前台工作，按關閉直接結束（資料安全已由 `WORK-SCHEMA-UPDATE-KILL-TEST` 證明）。
  - 做法：
    - vault-store：開檔時真的要改一個已有的資料庫，就在改之前通知一次（`MigrationRegistry::on_update`）。新建的資料庫（版本 0）不通知，已經是最新的也不通知。資料回填多一個不改資料的「還有沒有要做」判斷（`with_backfill(pending, batch)`），上次中途停下、版本都已記上的回填也在第一批之前通知。
    - vault-core：從那一刻算到這次開檔結束，成功、失敗或 panic 都一樣（`UpdateScope`，`schema_update_running`）。
    - vault-worker：`foreground_work()` 把它列在最後（`ForegroundWork::SchemaUpdate`）。vault-core 在 vault-worker 下面一層，登記表碰不到開檔，所以由 vault-core 記。
    - 提問加一項「正在為這個版本更新存檔」，下面寫「會停在中途，但存檔不會損壞，下次打開 PathKeep 會接著做。」（三種語言）。
  - 測試：
    - `vault-store/tests/migrations.rs` 新增一條：建新庫不通知；上次停在中途的回填在第一批前通知；已是最新不通知；加新版本時在套用前通知一次。拿掉「版本 0 不算」時它紅（已改回）。
    - E2E `schema-update-quit.spec.ts`，在 backup-integrity 設定的 v1 存檔上跑，排在 backup-integrity.spec 前面。fixture 的更新不到一秒，所以 debug build 的 `PATHKEEP_TEST_HOLD_SCHEMA_UPDATE` 在更新改第一個資料庫之前停住（`vault-core/src/test_support.rs`），並寫下哪個程序停著。關視窗會問、寫對字；「現在結束」讓 app 在更新途中結束，下次啟動重新開始更新；⌘Q 也會問；「不結束」同一個 app 繼續；「做完再結束」更新停著時不結束，放行後更新做完才結束；再開，存檔照常打開。後面 backup-integrity 的 9 條檢查這個被中途結束過的存檔，都過。
    - 證明抓得到：把 vault-worker 那一行暫時關掉（沒有提交），spec 等到了更新停住，但關視窗沒問，app 直接結束，紅在第 70 行。
  - 順帶看到：建索引那幾版沒有進度事件，畫面只寫「載入中」，記 BACKLOG `WORK-SCHEMA-UPDATE-SCREEN-EARLY`。新手引導完成設定時幾個步驟之間結束會留下什麼，另記 `WORK-ONBOARDING-QUIT-MIDWAY`。
  - `bun run check`（2026-11-15 08:31 UTC 跑完）：前端 151 個測試、Rust 全部；E2E 主設定 130 過、2 略過（真視窗 spec 本機不跑；`insights.spec.ts:628` 在那段時間不管什麼程式碼都會失敗，本機暫標 fixme、沒有提交，見 `WORK-E2E-SEARCH-TOPIC-BY-NOW`）；backup-integrity healthy 10 過（含 `schema-update-quit.spec.ts`）、damaged 1 過。之後在提交上、11:30 UTC 不改任何 spec 再跑一次 E2E：主設定 131 過、1 略過（真視窗 spec），backup-integrity 10 + 1 過。10:35 那次仍失敗在 `insights.spec.ts:628`：細掃後它在那天 10:30–11:20 之間通過、失敗交錯，見 `WORK-E2E-SEARCH-TOPIC-BY-NOW`。
- [x] **WORK-DRAG-ON-MOVE** — Xfce（xfwm4）上輕點拖動區，視窗黏著指標走（用戶 2026-11-15：「修」）
  - 原因：Tauri 2.12.5 的 `drag.js` 在按下時就請視窗管理員開始拖；輕點時請求到的時候鍵已經放開，xfwm4 仍開始移動，等下一次點擊才停。GNOME 不會。
  - 做法：Windows、Linux 的拖動標記改成 PathKeep 自己的 `data-window-drag`（`drag-region.ts`），由 `window-chrome/drag.ts` 處理：按下只記位置，按著移動超過 4 px 才 `startDragging`；雙擊照舊在第二次按下時最大化／還原。導航列與新手引導側欄原本直接寫 `data-tauri-drag-region` 的四塊空白也改走 `backdropDragRegion()`。macOS 照用 Tauri 的標記（輕點的問題只在 Xfce 見過，macOS 真視窗這裡看不了）。代價：開始拖時視窗比指標少走約 4 px，`startDragging` 不能指定起點。
  - 測試：真視窗的 E2E（`first-run-native-window.spec.ts`）先在 mutter 下檢查按鈕、拖動、雙擊，再換 xfwm4（只在這次 run 自己啟動視窗管理員時換，不動別人的桌面）檢查同樣的事，並在三個位置各輕點兩次，輕點後移動指標，視窗不能跟著走。拖動的檢查改成先小移一步再拖，容許 10 px。CI 加裝 xfwm4。瀏覽器代身的拖動判斷（`support/window-frame.ts` 的 `dragsAt`）認得新標記。
  - boxd（Ubuntu 24.04，4 vCPU，照 CI 的方式跑）：修之前的拖動程式碼，mutter 與 xfwm4 下的按鈕、拖動、雙擊都過，輕點 6 下有 3 下視窗跟著指標從 (40, 40) 走到 (200, 130)，紅；修之後 1 過（36.8 秒）。4 顆 CPU 被 stress-ng 佔滿時連跑 10 次，10 次全過，每次 28.7–29.5 秒。第一次壓力測試抓到 spec 自己的錯：連跑時第二次起顯示器上還留著上一次的 xfwm4，spec 只肯換「自己啟動的」視窗管理員，9 次失敗；改成 CI 的 `required` 就表示顯示器歸它，每次都先換成 mutter、再換 xfwm4。證據：`artifacts/investigations/2026-11-15-drag-on-move/`。本機 first-run 專案 5 過、1 略過（真視窗 spec）。
  - `bun run check`（2026-11-15 08:31 UTC 跑完）：前端 151 個測試、Rust 全部；E2E 主設定 130 過、2 略過（真視窗 spec 本機不跑；`insights.spec.ts:628` 在那段時間不管什麼程式碼都會失敗，本機暫標 fixme、沒有提交，見 `WORK-E2E-SEARCH-TOPIC-BY-NOW`）；backup-integrity healthy 10 過、damaged 1 過。11:30 UTC 不改任何 spec 重跑 E2E 也全過（見上一條）。
- **決定（2026-11-15，用戶同意）**：Codex 提議的「載入前與渲染程序崩潰時改用系統標題列」不做，理由寫在 `back-forward-window-frame-tradeoff.md`。

- [x] **WORK-RELEASE-REVIEW-BOUNDARIES** — 處理 PR #22 新審查的 API／channel／授權與測試完成條件。
  - 讀先：`RELEASE.md`、`docs/architecture/release-publication.md`、`scripts/lib/release-authorization.mjs`、GitHub release API 與官方 CLI 的 release edit 實作。
  - 真實 API 確認：notes-only PATCH 漏帶 `tag_name` 會移除私有草稿的 tag 關聯；已以明確 tag 修復，始終未公開。發布 PATCH 帶入並核對 tag／source／channel。
  - 重試與 verify／publish 都驗證 requested prerelease；完整 workflow subtree 未在 default branch 時，Actions 不建立新草稿，也不能公開。Owner 在本機以既有 workflow-authorized credential 預留私有草稿，沒有新增 repo secret。
  - 新回歸在舊程式得到 8 fail／21 pass；修正後 32 個交易測試通過。Checkpoint 測試保留原截止時間，同時等 WAL 與 counter 完成，實際 Rust 聚焦測試已過。新來源的完整 `verify`／`check:slow` 已過：151 個前端測試、134 E2E 過／1 平台略過，兩份鎖檔未變；證據：`releases/v0.5.0/release-review-rehearsal.json`。以新 SHA 重建私有產物。

- [x] **WORK-RELEASE-EMBEDDING-BLOCKER** — PR #24 已合併 main，修復內容與已驗證候選相同。
  - PR #24 的 `aec2004de37298c027893ac681e145cff6824753` 已 squash 合併為 `48239b552acab9a29edf80a5cc5ae4bf7f48f093`。本分支同步 main，保留已驗證的 checkpoint 測試完成條件；解衝突後的整棵 tree 與 `2059cb6e` 完全相同，之後只更新發布文件。
  - 修復程式沿用已審閱的 PR #24 head；本輪另修正 worker 的 keyring 隔離與時區測試的重複計算，詳見 `releases/v0.5.0/readiness.md`。
  - [PR #24](https://github.com/t41372/PathKeep/pull/24) 的遠端 CI 全數通過、既有審查 thread 已解決；發布仍禁止自動推進。

- [x] **WORK-RELEASE-TAG-TRANSACTION** — 使用者 2026-11-13 批准發布流程提案；PR #22 已合併，immutable releases 已啟用，v0.5.0 已鎖定。
  - 讀先：`docs/architecture/release-publication.md`、`RELEASE.md`、`releases/v0.5.0/readiness.md`、`program/quality-matrix.md`；GitHub immutable releases 與 repository API 官方文件。
  - 初始 published 檢查不是原子操作。改以明確 tag 共用鎖，草稿綁定 source SHA，建置與發布分開，發布只使用已審閱的 SHA／manifest digest。
  - 批准後核對管理員設定 `enabled=true`，以固定來源與 manifest 發布；API 確認 `immutable=true`、tag 指向已驗證來源，產物未替換。紀錄：`releases/v0.5.0/release-publication.json`。

- [x] **WORK-JS-FOLLOWUP-2026-11-13** — 納入 Dependabot #21 提出的五個最新版，再凍結 v0.5.0 候選。
  - 讀先：`docs/architecture/dependency-maintenance.md`、`releases/v0.5.0/readiness.md`、`program/quality-matrix.md`；PR #21 的 manifest 與鎖檔 diff。
  - Lucide 1.72.0、Motion 14.13.0、jsdom 31.0.1、Prettier 3.10.1、Vite 8.3.8。套用後本機 `check:js` 通過 119 個測試，JS audit 掃描 532 套件為零；`outdated:js` 沒有剩餘更新。
  - 舊候選的 CI／四平台建置已取消，以新來源重跑完整 gate 與 native draft。公開仍等明確 approval，v0.4.0 舊產物不變。
  - 新一輪登錄檔核對再納入 Motion 14.14.0／tslib 2.9.1；此前來源的 `verify` 已過，`check:slow` 被當日新增的 RUSTSEC-2026-0538 擋下。quinn-udp 鎖檔更新至修正版 0.5.16 後，完整 `verify`／`check:slow` 已過：141 個前端測試、134 E2E 過／1 平台略過，兩份鎖檔未變，不新增例外。證據：`releases/v0.5.0/release-transaction-rehearsal.json`。

- [x] **WORK-RELEASE-V0.5.0** — 使用者批准後已公開 v0.5.0，發布的是原已驗證的 11 個產物。
  - 讀先：`RELEASE.md`、`m4-full-polish/release-readiness-runbook.md`、`releases/v0.5.0/readiness.md`。
  - 已從 stash 恢復三語 notes、原始證據與 README banners，原 stash 保留。四處版本對齊 0.5.0；最終完整 gate 已過：151 個前端測試、134 E2E 過／1 平台略過、兩份鎖檔未變。證據：`releases/v0.5.0/release-review-rehearsal.json`。
  - 候選固定於 `release/candidate-v0.5.0` → `2059cb6e843f240d9440a9c731426e68192cb673`。四平台 11 個私有產物、實際 checksum／manifest 校驗與真實唯讀 verify 已通過；本輪只同步合併歷史與文件，不改標或重建相同程式。同步證據：`releases/v0.5.0/release-main-sync.json`；遠端紀錄見 PR #22／Release 草稿。
  - 14.4M 與跨平台驗收沿用使用者已確認的結果。Unsigned preview 須手動安裝，沒有 app 內自動更新；公開這條路須一併批准 macOS 簽章政策例外。

- [x] **WORK-RELEASE-MANUAL-ACCEPTANCE** — 使用者在要求先測試後，於 2026-11-13 明確批准現有候選發布。原候選 `2059cb6e`、manifest 與全部產物維持一致，已核對公開下載、latest、immutable 與發布後的建置／上傳略過條件。

- [x] **WORK-RELEASE-IMMUTABLE** — 已公開的版本再次觸發 workflow 時，只讀 metadata 並跳過建置與上傳，保護已審閱的 binaries。
  - 讀先：`RELEASE.md`、`m4-full-polish/release-readiness-runbook.md`、`releases/v0.5.0/readiness.md`、`program/quality-matrix.md`。
  - v0.4.0 公開後兩秒觸發了 tag push workflow；未設定 updater key 而失敗。新版保護也攔下手動 `draft=true` 沿用公開 tag 的覆寫風險，API 錯誤必須阻斷。
  - 先列失敗模式與 CLI／HTTP 回歸測試再實作；九個場景通過。含此保護的 `bun run verify`、`check:slow` 退出 0：119 個前端測試、134 個 E2E 通過／1 個平台略過，desktop build 與供應鏈檢查通過，兩份鎖檔 hash 相同。證據：`releases/v0.5.0/release-rehearsal.json`。

- [x] **WORK-LONG-READ-OUTAGE** — 一條跑不完的讀取讓整個 app 讀不到新資料（用戶 2026-11-13 回報：在 AI 設定點「繼續」建立索引之後，歷史只剩已載入的、洞察永遠載入中，後台任務停在舊狀態）。
  - 讀先：`docs/architecture/turso-migration-design.md` §4（讀取池與 Checkpoint）、`semantic-index-control.md`、`search.md`、`docs/plan/program/quality-matrix.md`（什麼時候才寫 unit test）。
  - 原因有三層，在卡住的進程（採樣、反組譯）、合成資料與真實存檔的本機副本上都確認了：
    1. `10f05828`（11 月 8 日）給 `ai_embeddings` 加了 `lineage` 欄與索引。建置開跑前數「還有多少造訪沒建索引」的那句 `COUNT`，Turso 從此改用「provider、model、lineage」那個索引：每筆造訪把整個 lineage 讀一遍。合成資料 2,000 筆 0.35 秒、16,000 筆 22.7 秒（平方成長）；同樣 8,000 筆在加欄之前的 schema 上是 6 ms。那次改動替另一句查詢加了索引提示並寫了測試，漏了這一句。升級後第一個真的開跑的建置就是用戶這一個。
    2. `vault-store` 的 writer 寫完要截 WAL 時先擋住新讀取，再等進行中的讀取離開，沒有上限。一條長讀取加上任何一次寫入，那個資料庫所有新的讀取與後面的寫入就等到它結束；Intelligence 的讀取讀 `archive.*` 時，Archive 也一樣。
    3. 搜尋索引器每 100 ms 輪詢一次，結尾無條件刪一次 outbox（刪 0 列也是一個寫入工作）。閒置時 archive 每秒九次以上 checkpoint，任何超過 0.1 秒的 archive 讀取都會碰上第 2 點。Intelligence 那邊是任務每 30 秒的心跳。
  - 修正：`COUNT` 指定 `idx_ai_embeddings_lineage_history`、照造訪 id 每 10,000 一頁、頁與頁之間看有沒有被要求停；writer 等讀取最多 50 ms，等不到就放行，最後一條讀取離開時再截，那條讀取還在的期間不再為它擋；索引器沒有新東西就不寫（開啟後第一次輪詢仍清一次當機留下的列）。
  - 測試十個，寫在修正之前：`vault-store/tests/admission.rs` 五個、`search/recovery_tests.rs` 兩個、`ai/tests_native/indexing/start.rs` 三個。其中五個在舊實作上失敗：讀取、跨資料庫的讀取、寫入不等還在跑的讀取；閒置的索引器不寫 archive；在既有索引上建置的查詢計劃。其餘守的是這次改動可能弄壞的地方（延後的截斷在長讀取結束後補做、當機留下的 outbox 列下次啟動清掉、計數的值、同一條長讀取不再反覆擋讀取：拿掉那條規則它會失敗），或要新程式碼才編得過（計數到一半可以停）。這些 E2E 重現不了：要幾十萬列才看得出來，或要一條被按住的讀取。
  - 驗收：真實存檔的本機副本（embedding 指向本機的假服務）上跑完整個增量建置。開跑到第一個 embedding 請求 6 秒，其中計數 0.8 秒；修之前同一句在同一份資料上每筆造訪要 70–150 ms，估計十幾個小時。建置期間另外跑的九千多次 Archive 與 Intelligence 讀取，中位數不到 0.1 ms，最慢 53 ms。`bun run check` 通過：前端 110 個測試，Rust 92 組，E2E 135 過。
  - 連帶的改變：讀取連線的頁面快取以前被那每秒十次的空寫入一再清空，現在會留著，長到設定的上限為止（每條連線 8 MiB；10 萬筆造訪的匯出跑幾次後兩條共約 14 MB，之後不再長）。`export_heap_stays_bounded_as_archive_grows` 原本靠快取被清空才量得到 2 MiB 以下，改成快取暖了再量：匯出本身在 1 萬與 10 萬筆都是 0.9 MiB。
  - 畫面上看到的「已暫停＋舊錯誤」是點「繼續」之前的快照（列與標題是兩個查詢，之後的都沒回）；「44 項失敗」是十月中的舊紀錄。
  - 同一天追加（第二個 commit）：讀取不再互相等之後，一條跑不完的語句就沒有任何症狀了，所以讓它進 log。一條語句跑超過 30 秒，`vault-store` 點名它（連線、多久、語句開頭，引號裡的字換成 `?`），每翻倍再記一次，結束時也記；`html5ever` 的警告不再進 `rust.log`（那天的 log 只剩它）。測試 `vault-store/tests/long_statement.rs` 先寫，在沒有這個功能時失敗。
  - PR #24 的審查（ChatGPT Pro 與 CodeRabbit，2026-11-13，都說沒有擋合併的）。五條意見逐條對照程式碼，都成立，是三個原因；另一條是驗證時自己發現的。一起改：
    1. 「已經等過的讀取」記在 writer 的迴圈裡，而且只記一條。迴圈一聽到「最後一條讀取走了」就把它忘掉，但那個通知可能是 writer 忙的時候留下的，之後又有讀取進來，於是同一條長讀取多擋一次 50 ms（ChatGPT；在真的 writer 上重現，30 次都重現）。另外，等的時候裡面有兩條長讀取，只記了待最久的那條，它走了之後又為另一條擋一次（自己發現，同一個原因）。改成記在閘門裡：放棄時記下當時最新的讀取編號，編號不比它大的讀取還有一條在，就不讓 writer 擋。迴圈不再有這個狀態。審查建議只刪掉「忘掉」那一行；沒有照做，因為第二種情況還在，而且測試仍然只能靠計時。
    2. `later_writes…` 把二十次寫入的磁碟時間算進 500 ms 的上限，磁碟慢就誤判（ChatGPT）。新增 `Metrics::truncates_put_off`（writer 放棄了幾次），`admission.rs` 改成讀它：不量時間，也沒有固定的等待，截止時間只用來不讓壞掉的版本卡住整個 suite。閘門的規則另有兩個不花時間的 unit test（等待上限設成零）。
    3. 慢語句的記錄只接在 `Session::with_statement`。先 `prepare` 再跑的語句（Insights 的重查詢與索引建置多半這樣寫）和 `integrity_check` 都沒被看（ChatGPT、CodeRabbit）。現在每條路都經過 `Session::watch`，逐列讀的語句讀到最後一列就算結束。成本量過：prepare 好的單列 INSERT 約 620 ns，多約 20 ns，在各次量測的起伏之內。
    4. log 那一行遮字串的程式不認得 SQL 註解：註解裡一個撇號，就讓後面的字串被當成語句本文印出來（CodeRabbit）。app 的語句裡有帶撇號的註解，但沒有把值寫進語句的地方，所以還沒有東西漏過。改成跟 `sql::tokens` 一樣分辨註解與四種引號，註解不印。
    - 測試先寫、先失敗：過期通知與兩條長讀取的兩個（各在改之前的版本上得到 2 次放棄，應為 1）、`long_statement.rs` 的 prepare 兩段（拿掉 `execute` 的登記、或讓讀完的游標繼續算，各自失敗）、遮字串的一個。閘門的兩個 unit test 要新程式碼才編得過。`integrity_check` 的登記沒有自己的測試：沒有辦法讓它停在半路。
  - GitHub 上這個 PR 的主要檢查（lint、建置、Rust、E2E，Ubuntu）通過，之後的供應鏈稽核失敗，跟這裡的改動無關：11 月 13 日發布的 RUSTSEC-2026-0538 影響 `quinn-udp` 0.5.14。它只因為 `reqwest` 的 `http3`（沒開）而列在 lockfile 裡，app 不編它（跑完整個 gate 的 target 裡沒有它的產物）。更新到修正版 0.5.16：lockfile 只改它自己的版本與 checksum，保留既有 Windows bindings（`cargo update` 會順手把另外九個套件的 `windows-sys` 換成舊版），不新增 advisory 例外。
  - 進 BACKLOG：`WORK-SLOW-READ-ALARM`（剩下的部分：E2E 檢查、畫面、中斷語句）、`WORK-INDEX-UPDATE-WALKS-ARCHIVE`、`WORK-UNBOUNDED-READS`、`WORK-STALE-WHEN-BACKEND-SILENT`、`WORK-EMPTY-WRITE-CHECKPOINT`；`WORK-TURSO-MINMAX-WRAPPER-AUDIT` 補了量測。

- [x] **WORK-RUSTIX-2026-11-13** — 新發布的 RUSTSEC-2026-0486 擋下 PR #20 的供應鏈 gate，更新既有間接依賴後重新驗證。
  - 讀先：`docs/architecture/dependency-maintenance.md`、RustSec 官方公告與 crates.io 的版本／依賴資料。
  - 11 月 11 日發布的公告影響 rustix 1.1.4；更新至最新修正版 1.1.6。保留既有 Windows bindings，不新增 advisory 例外。GitHub 的完整 `bun run check` 已過，失敗的是隨後的新公告掃描。
  - 修正後 `bun run verify` 與 `check:supply-chain` 通過；前端 110 個測試，E2E 134 過／1 個平台略過，Rust 91 組通過。兩份鎖檔前後 hash 相同，JS audit 為零，Rust 維持原有八項例外。證據：`releases/v0.5.0/pr20-review.json`。GitHub CI 43391437053 通過，PR #20 已合併至 `f4e4759e73f3`。

- [x] **WORK-PR20-REVIEW** — PR #20 的兩個審查問題已重現、修正並通過完整 gate。
  - 讀先：`docs/architecture/search.md`、`dependency-maintenance.md`、`docs/plan/program/quality-matrix.md`。
  - 搜尋清除時，舊動畫幀能在 passive cleanup 前寫回資料；先寫的 React 回歸測試在舊實作失敗。改在 commit 清理訂閱，queued updater 也檢查存活狀態。
  - Modal 的條件 subshell 會忽略 `errexit`，安裝失敗仍繼續準備；改以獨立 Bash process 執行 setup，失敗注入現在保留 exit 17 並停止後續命令。

- [x] **WORK-JS-DEPS-2026-11-10** — 更新 30 個既有 JS／TS 直接依賴，加入每日 Dependabot 更新與 Bun 鎖檔稽核。
  - GitHub 安全更新原已啟用，依賴圖當時只列出 43 個 npm manifest 項目。舊鎖檔稽核命中 19 套件／88 項公告，新鎖檔掃描 532 套件後為零。
  - TypeScript 7 編譯器搭配官方 6 API 供 ESLint 使用。同步更新 Tauri dialog／log 的 JS 與 Rust 版本。Onboarding 與主畫面各自掛載 router provider，Insights 測試查詢新版 Radix 的 `radiogroup`。
  - `bun run check` 通過，E2E 134 過、1 個平台略過。修正 Modal 的 `CI=true` 後，Linux desktop debug build 與供應鏈檢查通過。本機前端 107 測試及 build 通過。證據見 [dependency-refresh.json](releases/v0.5.0/dependency-refresh.json)。

- [x] **WORK-AGENT-HISTORY-CORE-2026-11-11** — 使用者指定的新工作：研究 agent harness 原生聊天儲存與既有備份工具，交付獨立 Rust 核心庫、CLI、E2E 與 Claude 接手文件；產品 UI／IPC 留待後續。
  - 讀先：`docs/architecture/agent-history-core.md`、`docs/architecture/research/agent-history/`、`docs/architecture/decisions/012-turso-storage-engine.md`、`docs/architecture/decisions/011-source-evidence-archive-and-capability-contract.md`、`program/quality-matrix.md`、`program/repo-baseline.md`。
  - 必做 Claude Code、Codex、pi、DeepSeek Harness；有可靠格式證據的其他來源一併納入。來源唯讀；resume／原始記錄遷移只研究。原始版本、附件、解析與查詢覆蓋分開報告。
  - 已交付：獨立 `agent-history` crate／CLI，四個必做來源加 Continue、Cline classic、Roo；raw revisions、加密、來源清單、解析版本、搜尋、匯出、offline reparse、reference bindings 與恢復。研究盤點 28 個專案，主要實作與格式證據固定 commit。
  - 驗證：macOS／Linux 核心各 220 項通過；`bun run check` 通過含 135 個桌面 E2E；7 個本機真實樣本 bytes 一致且未改原始資料；Linux 4 CPU／8 GiB 硬限額完成 14.4M（473.605 s、最高 262.39 MiB）。Windows／多 session 同量級／前端整合未驗。交接與去識別證據：`docs/architecture/research/agent-history/README.md`、`validation/`。
  - 使用者要求先寫失敗情境與測試，實際測試集中到最後。已確認可用本機真實記錄的隔離副本驗證；私人內容不提交、不送外部研究服務。跨平台實作逐項標示實際驗證與缺口。

- [x] **WORK-RELEASE-READINESS-2026-11-10** — 發布調查與本機預演紀錄；2026-11-10 已修正先前把環境限制／舊待辦誤列為發布阻斷的判斷，發布仍等明確 approval。
  - 讀先：`RELEASE.md`、`m4-full-polish/release-readiness-runbook.md`、`program/quality-matrix.md`、`BACKLOG.md` 中發布阻斷；依變更補讀 backup-integrity／store-schema／semantic-index-control 與發布 workflow。
  - 審查與三語發布筆記：`releases/v0.5.0/`。候選從 `89ed2040` 建立在 `var/release-preflight-2026-11-10/`；主工作目錄既有 README／banner 工作未納入。既有 main CI gate 有效；14.4M／跨平台驗收已由使用者確認，BACKLOG 的舊 scale 待辦已對齊；簽章路徑與發布 approval 另行確認。
  - 證據：`artifacts/release/2026-11-10-v0.5.0-preflight/`。目前 main 的完整 CI 成功；本次受限主機的 verify／E2E／DMG 無法完成，不能用來否定既有 gate／驗收。補充 JavaScript audit 的 19 套件版本都與 v0.4.0 相同，88 項紀錄需判讀適用性，不能整包升格為發布阻斷。已清掉本次編譯 cache，保留證據與本機 app 封存，沒有遠端 release／tag／branch／dispatch。

- [x] **WORK-RELEASE-0.5.0** — 2026-11-13 已公開（見上面的 `WORK-RELEASE-V0.5.0`）。以下是公開之前的紀錄：發布等待使用者明確 approval，簽章路徑另待確認。既有 gate 與使用者確認的 14.4M／跨平台驗收保持有效；新版 JS 鎖檔稽核為零，資料格式的降級限制是告知事項。修正後的依據與逐步發布預演見 `releases/v0.5.0/readiness.md`。

- [x] **WORK-BACKUP-INTEGRITY** — 瀏覽器重新編號時備份漏掉新紀錄還說成功（PR #18；2026-11-01 重做）
  - 讀先：`docs/architecture/backup-integrity.md`、`store-schema.md`（Archive versions）、`same-visit-across-sources.md`；`docs/features/archive.md`。
  - 原因：下一次備份只讀 `visits.id > 上次讀到的`、`UNIQUE(profile, source_visit_id)` 加 `INSERT OR IGNORE`、URL 用瀏覽器的列號找。Chrome 清除全部紀錄或重建檔案後從 1 重新編號，Firefox 把刪掉的最新列號給下一筆，Chrome 的下載編號 max+1：新紀錄全掉，run 照樣 `success`。行為對照 Chromium / Firefox 原始碼，並在一份真實 Chrome 歷史的副本上數過（只數筆數）。
  - 前一版（`88e9278b`，GPT 寫）每次備份重讀整個來源、在 Scratch 建 capture map、逐欄位比對 scalar、加 15 個 migration 與兩張 boundary 表；驗證報告的數字對不到原始檔（檔案已刪）。這次從 PR #16 的 tip 重寫核心，只帶過來站得住的部分（每個 profile 的結果與 `partial`、排程與狀態列、staging 的來源錯誤分類、E2E 與 v1 fixture、測試的環境隔離、Turso 0.8.3）。
  - 造訪的身分：設定檔 + 完整網址 + 瀏覽器自己的時間（不失精度，`visits.source_visit_time`）。同一次讀到的同身分列合併（重新導向）；Firefox Sync 截到毫秒的副本算同一筆；v1 的造訪在同網址同毫秒（Firefox 還要同種類）時拿到時間。有瀏覽器時間的列不存 fingerprint（毫秒的 fingerprint 會把不到一毫秒的兩筆併成一筆）。URL 以網址、搜尋詞以頁面網址、下載以 guid 認定。開啟者以 archive id 存（`parent_visit_id`），導覽只順著它走；v1 造訪的在更新時從列號換好（migration 15）。Observed interactions 讀造訪自己的停留時間，只有 v1 造訪查 evidence。
  - 讀多少（`read_plan`）：上次停的那一列還是同一筆造訪（網址、時間，Firefox 還有種類；id 最小的那列也這樣比），就讀之後的列再加最近 24 小時：之後的列走 rowid，之前的近 24 小時走瀏覽器的時間索引（Safari 沒有這種索引，照舊讀每列的時間）；不是（或 AUTOINCREMENT 的 sequence 也證明不了刪掉的那列不會被重用）就整個重讀並在備註說明。第一次、更新後的第一次、每週一次也整個重讀；整個重讀停在一半，下次從停的地方接著讀。
  - 結果：每個 profile 有 outcome（complete / unavailable / failed）；有 profile 沒完成是 `partial`，只有備份本身出錯才 `failed`。瀏覽器自己也顯示不了的列（沒有頁面那一列）在備註算出筆數，run 仍 `success`。
  - 排程：從上一次計入的備份（success，或至少讀完一個 profile 的 partial，手動的也算）開始時算，到「間隔減半個喚醒間隔」就跑，也就是最接近到期的那次喚醒；喚醒間隔安裝與 worker 共用一個定義。App 的「下次備份」用同一條規則估。排程健康的警告取最新一次真的跑了備份的結果。
  - Archive migrations 2–23，一個 DDL 一個版本；15 把 v1 造訪用列號記的開啟者換成 archive id（每批 5 萬筆、可接續、更新畫面有進度），16 記下 v1 最後一次 run，v1 造訪查 evidence 只看它之前的；17–19 記下 visits 表 id 最小的那列；20 標出 Firefox Sync 副本；21 記下下載是哪一份複製讀到的；22、23 給游標記住的兩列加上 Firefox 種類。開啟時不改其他資料，更新後第一次備份整個重讀。SQLCipher converter 複製完 v1 資料後兩個都再跑一次。
  - 備份後的連結預覽在背景做，備份回覆不等網路。
  - 測試：parser 的 `native_visits`、`read_plan` 的 unit test 與實作一起寫（先列失敗模式）；dedup / resume / Takeout 的既有測試照原本的斷言過（兩個 resume 測試改成跟真實流程一樣先標記整個重讀；接著讀時造訪從頭再讀，所以其中一個的 processedRecords 從 10,003 改成 20,003，新增筆數仍是 10,003）；E2E `backup-integrity.spec`（healthy v1 fixture，8 個場景）與 `backup-integrity-damaged.spec` 照 PR 18 寫的斷言過；途中抓到一個真的漏讀：fixture 把造訪全刪了再用顯式列號寫回 1–8，sequence 還停在 100，「那列刪了但 sequence 證明沒重用」就只讀 100 之後。加上「游標以下有比讀過的都新的造訪就是新造訪用了舊列號」（`newest_visit_ms`，走瀏覽器的時間索引），只有「頁面列不見的造訪」改成備註加 `success`，拿掉一個只是在找舊版文案的反向檢查。
  - 量測（M5 Max、release、加密、合成 100 萬筆，原始輸出在 `docs/architecture/research/2026-11-backup-integrity-1m/`）：新存檔第一次備份 157 s（RSS 1003 MiB）；之後沒有新東西的備份 0.6 s；每週整個重讀 32 s；同一份資料的 v1 存檔更新後開啟 4 s、第一次備份 38 s、沒有多出任何一筆，100 萬筆都有瀏覽器時間、50 萬個開啟者都換成 archive id。量在第二次審查的兩個修正與第五輪之前（一個在每筆讀到的造訪多一次比較，一個給新造訪的檢查加上界，仍是一次時間索引查詢；第五輪在每次直接複製前後多讀三個檔案的大小與時間、Firefox 的配對多比一個欄位，量的是 fixture 檔案，走線上備份），之後沒重量。14.4M 與目標機當時未量；2026-11-10 使用者已確認驗證完成，`WORK-BACKUP-INTEGRITY-SCALE` 舊待辦已對齊。
  - 最後一次審查（Codex，讀碼不跑；十條，逐條對照代碼）全部確認並修：匯入預覽沒有記住已配對的 v1 造訪，兩筆新的都算成已有、匯入按鈕不見（預覽改成跟匯入一樣記住）；v1 的開啟者在其中一筆拿到瀏覽器時間後斷掉（改成更新時就換成 archive id，導覽只看它）；整個重讀停在一半，已讀那段等著的開啟者只在記憶體（接著讀時造訪從頭再讀、URL 照舊接著）；讀完才找到的開啟者一個交易寫完（分批）；重新導向的後一步合併後變成自己的開啟者（擋掉）；Insights 用瀏覽器列號配開啟者（改用 archive id，structural v13，會重建一次）；過期的 v1 造訪拿到後來同列號造訪的停留時間（只看 v1 自己 run 的 evidence）；頁面列不見的列讓每次備份都整個重讀（檢查也 join 頁面）；重播舊 checkpoint 把停留時間改回 0（只增不減）；首次設定把 Safari 以外的部分完成顯示成全綠（加一句說明）。測試：`identity_cases` 四個場景（合併的重新導向不是自己的開啟者、晚到的開啟者、重播不倒退、v1 開啟者、預覽只配一次；合併那個把修法拿掉會失敗），`read_plan` / `native_visits` 各加一個；Insights 的 fixture 照實補上 `parent_visit_id`。
  - 修完後請它只看修改的部分（Codex，讀碼不跑；五條，這裡兩條，逐條對照代碼）都確認並修：預覽配到 v1 造訪後，同一重新導向的第二列（同網址同時間）被算成新的，匯入其實會把第一列的時間蓋上去、第二列併進同一筆（預覽改成記得匯入會給的身分，新的與蓋上的都算）；瀏覽器檔裡時間超過 9999 年的列，parser 存成 9999 年，檢查卻拿瀏覽器的原值比，每次備份都整個重讀（記錄最新時間與檢查都不算這種列）。`identity_cases` 兩個場景與 `native_visits` 一個測試，修法拿掉都會失敗。
  - 最後再請它只看這兩個修正（Codex，讀碼不跑）：這裡一條，確認並修：parser 把 Safari 的秒四捨五入到毫秒，檢查用的界線卻是直接換算，差半毫秒；9999 年前最後半毫秒的 Safari 時間在記錄最新時間時不算、檢查時又算，每次備份都整個重讀（下界也差同樣的半毫秒）。界線改成 parser 換算的反函數；unit test 先失敗再過。
  - 第五輪（2026-11-01，ChatGPT 對整個 PR 的審查，十三條，逐條對照代碼，確認的才修；審查建議的修法有兩條不採用，理由在下面）：
    - 確認並修：瀏覽器開著時，備份讀的是直接複製的檔案。Chrome（`sql::Database` 排他鎖）與桌面版 Firefox（`unix-excl`）執行時一直鎖著歷史檔，線上備份等滿 busy timeout 一定失敗（瀏覽器原始碼查證，本機用 SQLite 重現），所以直接複製是開著時的常態；複製剛好碰上寫入，副本可能新舊頁面混雜、照樣能開，那次仍算成功。早於這個 PR（2026-06）。改成複製前後比對主檔、WAL、journal 的大小與修改時間，變了就重新複製，最多五次，一直在寫就這個 profile 這次讀不到（`partial`）、下次再試；前一次複製到、這次已經不在的 journal 從副本拿掉。審查建議的「BUSY 就重試、一直失敗就判失敗」不採用：瀏覽器開著時每次備份都會失敗。三個 unit test 先寫（用會在複製時寫入來源的步驟驅動重試）。
    - 確認並修（同一個 commit）：檔案打開後讀到一半失敗記成 `unavailable`，改成 `failed`（是資料夾時仍是 `unavailable`）；線上備份一次複製所有頁（分步時中間有人寫就從頭開始）；需要修復的副本（當機留下的 hot journal）不再說「正在使用中」，另有三語的 `staging-fallback-repaired-copy`。
    - 確認並修：讀完最後一批之後才寫的開啟者不在游標的交易裡，備份在那之前被打斷（程序結束、停止、檔案中途失敗）時，下一次一般備份不會再讀那些列，Sync 寫的舊時間子造訪要等每週的整個重讀才有開啟者。改成每批存的是這次讀開始時的造訪標記，讀到的標記在開啟者寫完之後才存，被打斷就從開始的地方再讀。Rust 場景測試先寫、先失敗（用進度回呼在列存好後停下備份）；備份中途做的安全快照測試原本鎖住「標記跟著每批前進」，改成驗證從還原的副本再備份一次每筆造訪剛好一筆。
    - 確認並修：`name_openers` 整段包成來源錯誤，裡面寫存檔的錯（磁碟滿、資料庫壞）也變成這個 profile 的部分失敗、整次 `partial`；而讀完之後的來源錯誤又讓這個 profile 的統計全是 0。改成只有讀瀏覽器檔案那一步算來源錯誤，寫存檔的錯讓備份失敗；讀完之後的來源錯誤照已存的統計回報。沒有測試（注入存檔寫入錯誤要另外的 seam）。
    - 驗證時另外找到並修：之後的讀取點出另一個開啟者時會換掉已存的開啟者。Chrome 刪除一筆造訪時把它的子造訪指向它的開啟者，而存檔還留著被刪的那筆，換掉就丟了原本對的連結，也跟「列號與 transition 照第一次讀到的」不一致。改成只在原本沒有時填上。場景測試先寫、在舊規則下失敗。
    - 確認並修（PR 自己的回歸）：Safari 選了但沒有完整磁碟取用權時，這個 PR 讓每次備份都是 `partial`；選單列的狀態只在同一個程序裡手動備份後看得到，重開或排程備份之後只讀最後一次成功，所以一直說「還沒有備份過」或很舊的時間。改成從存檔的 runs 與排程 ledger 讀最新一次結束的備份，未完成或失敗比最後一次成功新就照實顯示。Rust 測試是跟修法一起寫的，把修法拿掉時失敗（顯示較舊的「已備份」）。
    - 部分成立並修：刪除所有資料只等 AI 與 Insights 的背景工作，沒等連結預覽（閒置結束時有算它）；抓圖的兩個執行緒不看停止。不會把資料寫回來（存檔關了寫入就失敗），但刪完之後還會繼續抓清單上的網址。改成刪除跟閒置結束用同一個計數，抓圖執行緒繼承這一輪的停止，抓完手上那頁就停。一輪 panic 時 lane 一直看起來在跑、之後不再預抓（找不到實際會 panic 的地方）：guard 在 unwind 時把 lane 設回空閒。沒有測試。
    - 不採納、但補了測試與收緊：Firefox「其中一個時間剛好在整毫秒」的規則。比 base 的毫秒指紋合併得少，Firefox 自己的 Sync 也用（毫秒、種類）認回傳的造訪；沒有這條，重設後的 Sync 會讓整台裝置的歷史存兩份。改成也要種類（transition）相同，跟 Firefox 一樣；原本只有輔助函式的測試，現在有 Sync 副本被認出、不同種類不被合併兩個場景（後者在舊規則下失敗）。審查建議的「兩筆都存、另記可能相同」不採用。
    - 看過、不改：沒有 guid 的下載（Chromium 的 schema 裡 guid、路徑、時間都是 NOT NULL，Firefox 與 Safari 不讀下載；改成永不配對反而會每次備份都多存一筆，因為下載每次都整個讀）；匯入預覽的 64 位元雜湊（14.4M 新列時約十八萬次預覽有一次少算一筆新造訪，匯入本身比的是完整身分，存完整身分要好幾 GB；理由寫進 `identity::Preview` 與文件）；預覽警告寫回觸發它的那次備份（同一時間只有一個備份，寫的是彙總，合併請求是文件寫明的設計）；規模沒驗證（已在 `WORK-BACKUP-INTEGRITY-SCALE`）。
    - 看過、記進 BACKLOG：只填上開啟者的備份不會讓 Insights 重建，append 也不重算舊造訪（`WORK-INSIGHTS-LATE-OPENERS`；整個重建在 14.4M 要 40–100 分鐘，不能每次這樣做；Navigation 與時長是即時讀的，不受影響）；最後造訪時間沒變時標題不更新（`WORK-URL-TITLE-REFRESH`，早於這個 PR）；刪除所有資料不等正在跑的備份（`WORK-WIPE-WAITS-FOR-BACKUP`，早於這個 PR）；瀏覽器開著時每個 profile 先空等兩次 5 秒（`WORK-STAGING-BUSY-WAIT`，早於這個 PR）。
    - 要用戶決定：瀏覽器開著時每次備份都有一條「正在使用中，讀的是副本」的警告。現在副本有驗證了，可以改成備註；playbook 寫的是「降級的 staging 要看得到」，所以沒改。
  - 第六輪（2026-11-02，ChatGPT 對整個 PR 的審查，十二條，逐條對照代碼，確認的才修；審查建議的修法多數不採用，理由在下面）：
    - 確認並修（第五輪帶進來的回歸）：每批只存讀開始時的標記，對整個重讀也這樣做，而整個重讀的開始標記是 0；被打斷的整個重讀下次 `Continue` 時 `still_holds` 看到 0 就直接放行，瀏覽器在兩次之間把檔案重做了，URL 那段就從舊檔的游標接著讀，新檔 id 低的頁面列（輸入次數、隱藏）讀不到。改成只有「讀上次之後的列」才保留開始標記；整個重讀照樣每批存讀到的列（它的造訪本來就從第一列重讀，開啟者不受影響），接著讀時要那列還是同一筆。場景測試先寫，兩個修法都拿掉時失敗。
    - 部分成立並修：「上次讀到的那列」本身不足以證明 visits 表沒被重做。Chrome 清除全部紀錄會重建表、id 從 1 開始；之後 Sync 寫回超過游標的舊造訪、游標那列又被刪掉時，序號替它擔保，游標以下也沒有比讀過的更新的造訪，就只讀游標之後。審查要的「來源世代」（schema cookie、root page）做不到：SQLite 線上備份會把副本的 schema cookie 改掉，root page 重建後可能是同一頁。改成也記 visits 表 id 最小的那列（migrations 17–19）：同一張表只會往上刪，id 最小值只升不降；變低或換了一筆就整個重讀，被打斷的整個重讀也從頭開始。Chrome 每天從底部刪 90 天前的造訪，最小 id 上升不算。這仍是證據不是證明（兩列都剛好被刪的表重做能通過），每週整個重讀補；`read_plan.rs` 與 `backup-integrity.md` 寫明了。read_plan 測試先證明只看游標時會放行。
    - 確認並修：v1 造訪在同一毫秒、同一網址有好幾筆時，第一個讀到的列拿走 archive id 最小的那筆，重新編號後兩筆的時間對調。改成先挑同一種 transition 的（v1 原本就靠它分開，重新編號不會改），再挑列號相同的，都分不出才取第一筆。審查要「分不出就不配」：那會讓同一筆存兩份，不採用。場景測試在舊規則下失敗（時間差 -500 µs）。
    - 確認並修：讀到一半失敗的 profile，它的 source batch 一直是開始時的空 coverage 與預設 capability，已存的列卻指著它。改成失敗時寫上已存的 coverage 和結束的原因（`notes_json` 一條 warning）；只有讀完才知道的 capability 與 schema observation 留空。場景測試先失敗。
    - 確認並修（PR 自己的回歸）：到期判斷把 `partial` 也算進去，所有 profile 都失敗、什麼都沒存的 run 也讓下一次排程等滿一個間隔；base 只算 `success`。改成至少一個 profile 讀完的 `partial` 才算。Rust 測試先失敗。
    - 確認並修：命名開啟者的最後一段（讀瀏覽器檔案、寫存檔）不聽停止。改成每一批前檢查。沒有專門的測試（要一萬筆以上等開啟者的檔案）。
    - 部分成立並修文件：直接複製的「沒有寫入」只看大小與修改時間。加上建立時間（檔案被換掉時會變）；文件寫明前提（APFS、NTFS、ext4 的時間精度，秒級的 FAT/exFAT 不成立）。審查要兩次複製比對內容：每次備份多讀兩次整個檔案（14.4M 時是幾 GB），不採用。
    - 部分成立並修文件：刪除所有資料等連結預覽最多 30 秒，一頁最多兩個 15 秒的請求，等滿時可能還有一個請求在路上；結果寫不回已關的存檔。`og-images.md` 寫明。panic 時丟掉等著的要求不改（panic 本身是 bug）。
    - 修完後請 Codex 只看這一輪的修改（讀碼不跑）：兩條，都確認並修。(1) 文件還寫「`partial` 都推進到期時鐘」，改成跟代碼一致。(2) checkpoint replay 讀的是舊的檔案副本，卻照樣存 profile 的游標：副本的列號超過現役游標時，游標就被推過現役檔案之後才加進來的列；那些列裡游標那筆被刪、序號又超過它時，下一次備份只讀游標之後，中間的造訪要等每週的整個重讀。第五輪完整跑完的 replay 在最後一步也會這樣（MAX），這輪改成每批都存，中斷的也會。改成 replay 不存任何游標，只記最後讀的 source batch。場景測試先失敗（游標變成副本的 9，不是現役的 2）。
    - 用戶決定後改（2026-11-02）：Firefox Sync 的整毫秒配對不再把副本併進它多半是的那筆。副本照樣寫成自己的一筆、留著自己的時間，用跨來源同一次造訪的機制（`same_as`、`reverted_at`）藏在已存的那筆後面，只算一次；它打開的造訪指向算進去的那筆，下一次備份讀到同一列時用自己的時間認出它，不會再存一份。兩筆不同造訪剛好撞上時也都保留。場景測試在舊的合併規則下失敗（只剩兩筆）。請 Codex 只看這個改動：三條，都確認並修，每條的場景測試在拿掉它的修法時失敗。(1) 一筆隱藏的副本在同一次讀取裡可以配給兩列：配到的那筆副本沒被占用。(2) 匯入預覽與匯入占用的不同：讀到副本本身時，匯入連算進去的那筆也占用了，同一毫秒的下一列就變成新的造訪，預覽卻說已有；改成只占用副本（算進去的那筆自己的列之後還可能讀到）。(3) 瀏覽器檔案匯入可以寫進同一個設定檔：復原第一個匯入時副本頂上，恢復後兩筆都算。第一版在恢復時重新推一次規則，再審指出兩個反例（同一次讀取裡分開算的兩筆被配成一組；經過已復原的中間那筆才連起來的一組配不回去）：哪幾筆是一組只有寫入的那次讀取知道。之後再四輪讀碼又找到：改成照組裡的指向時可見數被重複增減；指向跟著組換到 Takeout 後恢復的瀏覽器紀錄搶不回代表；Sync 副本經過 Takeout 頂上的組被帶走、之後又被提升；一律指向或恢復時接手的指向，被跨來源「一秒內算同一次」一路帶到同一個瀏覽器的另一次造訪或另一個設定檔的造訪，兩次不同的造訪恢復後只算一次。根源是那條一秒規則會遞移地合併組，任何跟著組走的指向都可能綁錯；每補一個順序就冒出下一個。最後的做法是讓 Sync 副本完全離開跨來源的機制：寫入時藏在它跟的那筆後面，之後 `promote` 與 `FOLLOW_SQL` 都略過它（寫入它的那次讀取在 `visits.sync_copy` 標記，migration 20；先試過從資料推：只看設定檔時同一份 Takeout 的兩筆被當成 Sync 副本，再加「有 Firefox 時間」時匯入到 Takeout 設定檔鍵下的 Firefox 檔案又被當成了；規則 2 也接受 Chromium 的造訪當原本那筆，改成兩邊都要 Firefox 時間。各加場景或測試，在前一版失敗），它永遠跟著那筆；跨來源的復原與恢復照 main 原樣，不加任何指向。代價：Sync 副本跟的那筆的匯入被復原時，這次造訪不算（有別的來源的副本時由它頂上），恢復時一起回來；從不算兩次、不丟任何一筆。main 早就有的一種情形（兩個匯入都復原、代表的那個最後，先恢復另一個時副本仍藏在看不到的代表後面）沒修，修法必須用跟著組走的指向，記 `WORK-SAME-VISIT-UNDONE-STAND-IN`。十九個場景，每一步檢查各匯入的可見數；審查的最後五個順序各在前一版失敗。限制：匯入復原期間才寫進來的副本沒配給它，恢復後兩筆分開算。
    - 看過、不改：預覽的 64 位元雜湊（第五輪理由不變）；只改開啟者的更新不觸發 Insights 重建（`backup-integrity.md` 本來就寫明要等下一次完整建置，`WORK-INSIGHTS-LATE-OPENERS`）。
    - 本機完整 `bun run check`（2026-11-02，這一輪最後的 commit，含 #16 的最後修正）：Rust 91 組、前端 unit 92、E2E 主專案 121、健康的 v0.4.0 存檔 8、損壞的 1，全過。
    - 看過、記著：14.4M 與目標機的量測（`WORK-BACKUP-INTEGRITY-SCALE`，當時待辦；2026-11-10 使用者確認已驗證）。
  - 第七輪（2026-11-03，ChatGPT Pro 對 PR 18 相對 #16 的增量的審查，三條確定問題、Windows、兩條已知的、效能一條；逐條對照代碼，每條先找根因再修）：
    - 確認並修（PR 自己的回歸）：回放舊 checkpoint 會把已完成的下載寫回進行中，`recorded_at` 也改成回放的時間。main 對下載只 insert-or-ignore；這個 PR 改成照 guid 更新，卻沒比新舊。把 ingest 每個依來源更新現有紀錄的地方都查過：網址看 `last_visit_ms`、造訪的欄位只增不減、搜尋詞與 favicon 只新增，只有下載的狀態能往任何方向變、列裡也沒有東西說哪個比較新，根因在這裡。每份來源帶上複製的時間（`ProfileSnapshot.captured_at_ms`：備份與匯入是複製開始時，回放是 checkpoint 的時間），下載存 `observed_at_ms`（migration 21；之前的列用 `recorded_at`），較早的複製不動它，只有它有的下載照樣補進來。兩個場景測試，拿掉判斷時回放那個失敗。
    - 確認並修：Firefox 同一網址、同一時間、不同種類的兩筆被當成一筆。Firefox 本機寫的時間到微秒，實際只會在 Sync 切到毫秒時遇到，但身分規則本身漏了：Firefox 和它的 Sync 都靠種類分這兩筆。根因是身分散在三處各自比：capture 的 `find`、預覽的雜湊、沒讀到的開啟者（`VisitMark` 沒有種類）。收成 `identity::same_event` 一處，Firefox 比時間加種類，`VisitMark` 帶 `kind`；Chrome 不變（redirect 的幾跳同時間、不同種類，是同一次）。
    - 確認並修：只有 Sync 副本的檔案，預覽說「都已經在存檔裡」、沒有匯入鈕，但匯入其實會把副本寫進去。根因是預覽回 `bool`（有沒有），匯入卻有三種結果（新增、已有、寫入但算在別處 `sameVisitItems`）。預覽改回同樣三種（`Previewed`），卡片多一行說幾筆是同步副本，有副本就有「匯入 N 筆」，匯入結果也列出來；三語文案。Browser Direct 匯入時跨來源的副本一定是瀏覽器勝出、不會被藏，所以這條路上「算在別處」的只有 Sync 副本。場景測試走真的預覽與匯入 API，E2E（`browser-import.spec`）在卡片上跑一份被 Sync 重建、只剩副本的檔案。
    - 部分成立，修說法、記 BACKLOG：直接複製的「沒有寫入」靠修改時間，在 macOS 與 Linux 成立；Windows 的 `WriteFile` 文件說寫入用的 handle 關掉前 last-write time 不一定更新，Chrome 一直開著它。註解與 `backup-integrity.md` 原本說 NTFS 也成立，改正。main 連這個檢查都沒有，不是回歸；這台沒有 Windows，量過才選修法：`WORK-WINDOWS-RAW-COPY-CHECK`。
    - 看過、不改：只補開啟者時 Insights 不知道要重建（已在 BACKLOG，審查也這麼說）；撤銷一個匯入連帶藏起另一個匯入裡的 Sync 副本（第六輪的取捨，文件寫著；要兩次匯入同一 Firefox profile、互相是副本，再只撤其中一個，恢復就回來）。
    - 看過、不改：增量讀取的 `id > ? OR visit_time >= ?` 讓 SQLite 掃整張 visits。在 100 萬筆的 Chrome 結構上量過：`SCAN visits`，約 22 ms。每次備份本來就把整個瀏覽器檔案複製一遍，多掃一次是同一個量級，為此把查詢寫複雜不划算。
    - 修完後請 Codex 只看這一輪的修改（讀碼不跑），與 #16 一起：一條確認並修，存檔從沒見過這個 profile 時，預覽完全不比身分，Chrome redirect 的兩跳算成兩筆新造訪，匯入卻寫成一筆（PR 18 的身分規則帶進來的）；改成預覽一律走 `Preview::classify`，沒有 profile 時只比檔案裡的，測試先跑、拿掉修法時失敗。一條不改：重建的 Firefox 檔案在同一個 row id 放進網址、微秒時間都相同、只有種類不同的另一筆，讀取計畫的哨兵看不出來；這種檔案不會出現。
    - 本機完整 `bun run check`（2026-11-03，#18 這一輪最後的 commit，含 #16 的全部修改）：Rust 91 組、unit 102、E2E 122 + 8 全過；最後一段 E2E 的 1 個在 gate 裡沒起來（隨機選到的 bridge 埠 44438 正被別的程式占著），單獨重跑通過。
  - #16 合併之後（2026-11-08，合併 commit `298a748c`）：這個 PR 自己的 commit rebase 到 main 上，只有 CHANGELOG 衝突（兩邊都在末尾加了一條，兩條都留）；`move.spec` 的十分鐘跟 #16 那份一字不差，自然消掉。第五到第七輪的紀錄併成一個 commit。本機完整 `bun run check`：Rust 91 組、unit 102、E2E 主專案 125、健康的 v0.4.0 存檔 8、損壞的 1，全過。
  - 第十一輪（2026-11-08，ChatGPT 對 rebase 到 main 後 `0ed981b9` 的審查，一條 P1；第八到第十輪審的是 #16，這個分支沒改；附兩次真的 v0.4.0 存檔 E2E、兩個 Rust 場景與一行的因果驗證）：
    - 確認並修：配對 v1 造訪（規則 3）時，Firefox 的種類只是「優先」，沒有同種類的就拿別種的。重新編號的檔案裡，v1 沒存到的另一種造訪先讀到，就占走那筆 v1 造訪、蓋上自己的時間（種類照舊）；原本那列隨後時間、種類都跟它對上，新的那筆沒寫進去，run 照樣成功、新增 0，之後的增量備份也不會補。兩筆在同一毫秒、不同微秒時，存下的那筆配上另一列的時間，下次整個重讀再多出第三筆。匯入預覽說有 1 筆新的，匯入卻是 0，同一個原因。根因：第七輪把 Firefox 種類收進 `same_event`（規則 1、2、預覽），規則 3 與讀取以外的開啟者找 v1 造訪的退路沒跟上。v0.4.0 原樣存 `visit_type`，它的指紋也含 transition，所以一筆造訪自己的列一定同種類，要求種類不會漏配自己那筆。改成一個 `identity::same_kind`，先過濾已載入的候選，每條規則與開啟者都用它；不加查詢。Chrome 不變（redirect 的幾跳同時間、不同種類，是同一次）。觸發條件少見：Firefox 同網址同毫秒有兩種造訪、v1 只存到其中一筆、檔案重新編號後沒存到的那筆先讀到；修法是讓規則一致，不是多加防禦。
    - 測試：`firefox_legacy` 四個場景（同微秒、同毫秒不同微秒、加密匯入的預覽與匯入、讀取以外的開啟者），原規則下都失敗；`backup-integrity.spec` 在第一次備份前把 Firefox 檔重新編號、在舊列前加另一種，原規則下 run 成功但新增 1（應為 2），修後通過，下一次備份不再新增。Codex（gpt-6.1-sol）照我寫的說明實作，我逐行審查。
    - 順手更正：`store-schema.md` 與上面還說 v1 造訪的導覽照舊用列號，其實更新時（migration 15）就換成 archive id 了。
    - 本機完整 `bun run check`：Rust 91 組、unit 102、E2E 主專案 125、健康的 v0.4.0 存檔 8、損壞的 1，全過；`audit:rust`、`deny:rust` 也過。
  - 第十二輪（2026-11-09，ChatGPT 對 `545f9a37` 的審查，三條，各兩次重現並附因果對照）。三條都成立，嚴重度都比審查說的低：
    - 確認並修，推翻第七輪「不改」的一條：讀取計畫的游標只比網址與時間。備份停下的那一列被刪，Firefox 把列號給同網址、同微秒、不同種類又早於 24 小時的造訪時，游標當它是同一筆，那次與之後的增量備份都只讀游標之後，run 成功、新增 0，要等每週整個重讀。第七輪 Codex 看過「重建的檔案」這個變形、記為不會出現；這次審查用 Firefox 正常的列號重用（真的 DELETE 再 INSERT）重現，前提不同。游標記住的兩列（停下的、最低的）都存完整身分：migration 22、23 加種類，`read_plan::same_mark` 一處比，種類的定義跟 `VisitMark` 同一個（`VisitTable::identity_kind`，Chrome 的 transition 不算）。之前存的 Firefox 游標沒有種類，下次整個重讀一次。很少見；修法是讓游標跟其他身分規則一致，不加查詢。
    - 修，推翻第七輪「不改」的另一條：增量讀取的 `id > ? OR time >= ?` 讓 SQLite 掃整張 visits，「沒有頁面的造訪」計數有統計資料時也掃。實際成本：真實存檔約 37 萬筆，任一瀏覽器檔每次備份多約 20 ms；目標規模（單一檔 1440 萬筆，Chrome 只留 90 天，到不了）約 0.8 s，都在每次備份複製整個檔案的成本之內，用戶說修不修由我。修的理由是同一個條件寫在四處（三種瀏覽器的讀取與那個計數），合成 `browser-history-parser` 的 `visit_query` 一處：游標之後的 rowid 範圍，加上用瀏覽器時間索引找的游標以下近一天，依 id 合併，兩段不重疊；`CROSS JOIN` 與 `+id` 固定計畫。與原查詢逐列逐欄比對（含邊界、Sync 舊時間、沒有頁面的列、Safari 的 REAL、沒有索引的檔案），Chrome、Firefox 用 `FullscanStep` 鎖住 0 次全表掃描（有無 ANALYZE）。Safari 的檔案沒有以時間開頭的索引，近一天那段照舊讀每列的時間（走較窄的索引），步數與原查詢相同。測試資料的索引原本是編的（Safari 有個不存在的時間索引），改成三種瀏覽器真的那些（Chromium、Firefox 原始碼對過名稱與欄位）。
    - 確認並修：排程健康取最新一次喚醒，而至少讀完一個 profile 的 `partial` 會推進到期時鐘，下一次喚醒就是「未到期」，「上次排程備份未完成」的警告一個喚醒後就消失，什麼都沒重試。改成取最新一次真的跑了備份的結果（success、partial、failed、interrupted），略過未到期、讓位給別的備份、還在跑的喚醒；排程成功才清除。選單列不動：它讀 ledger 時不知道醒來時間，故意不把中斷算進去。
    - 順手修（main 上就有，用戶要求一起修）：預設的「每小時」實際兩小時才備份一次。到期從上一次備份「結束」算、要滿一個間隔，而喚醒間隔等於備份間隔，:00:05 結束的備份到下一個 :00 只過了 59 分 55 秒，被判為未到期；每天、6 小時喚醒時是 30 小時一次。改成從上一次計入的備份「開始」算，到「間隔減半個喚醒間隔」就跑，也就是最接近到期的那次喚醒；喚醒間隔在 `vault-platform` 的 `ScheduleParameters::wake_interval` 定義一次，安裝排程與 worker 共用（含 Linux 取整的格線：90 分鐘每 30 分鐘醒，在第 90 分鐘跑）。App 顯示的「下次備份」原本用上次成功的結束時間、逾期時對齊 6 小時格線，改由 Rust 用同一條規則沿最新喚醒的格線估（`next_scheduled_backup_at`），前端只把過期的快取往後推整數個喚醒；設定視窗顯示平台實際的喚醒間隔，三語。
    - 測試：游標的三個 `read_plan` 測試、兩個方向的真實備份場景（`firefox_cursor`）與 `backup-integrity.spec` 的「重用的 Firefox 游標」在原規則下失敗（E2E 得到 `['success', 0]`，應為 1）；查詢的三組契約測試裡兩組在原查詢下失敗；健康五條、到期七條、估算八條與前端五條都先失敗。
    - 供應鏈：審查之後 RustSec 新增四條。`rmcp` 三條（RUSTSEC-2026-0457、-0461、-0462），升 3.9.0。`libsqlite3-sys` 一條（RUSTSEC-2026-0459，SQLite 3.54 前的 WAL 讀回未初始化記憶體）：修補版 0.39 的 `bundled-sqlcipher` 用 `sqlcipher-src =419.0.6`，包的是 SQLite 3.53.4，公告自己寫仍受影響；升上去只會讓稽核閉嘴，還多一個個人維護、2 顆星的新依賴（`WORK-SQLCIPHER-SQLITE-354`）。用戶同意先加進允許清單（理由寫在條目裡，上游修好、升級後刪掉；過期的條目會讓稽核失敗）。
    - Codex（gpt-6.1-sol）照我寫的說明分三次實作，我逐行審查；設定視窗載入時那句話的占位、commit 的拆分是我做的。
    - 本機完整 `bun run check`（最後一個有程式碼的 commit）：unit 107、Rust 91 組、E2E 主專案 125、健康的 v0.4.0 存檔 9、損壞的 1，全過；`deny:rust` 過；`audit:rust` 原本只卡 RUSTSEC-2026-0459，加進允許清單後過。三個修正 commit 各自單獨過 fmt、clippy 與相關測試。
  - 沒做：v1 已經造成的錯綁（被重用的列號改掉網址的 URL 列）不修，沒有紀錄能說哪個對。瀏覽器檔案匯入的「頁面列不見」不另外寫備註。14.4M 與目標機的量測、Sync 從新到舊寫的大檔（開啟者大多在後面）進 BACKLOG。
- [x] **WORK-PR16-REVIEW-2026-10-29** — 驗證 ChatGPT 與自己對 PR #16 的審查，修確認的問題
  - 每條 finding 先當假設對照代碼驗證；判定與理由見 PR 描述。確認並修的：
    - 語意索引改成「代」：每次 pass 寫一個完整的新代（`derived/vectors/<table>/<lineage>/g<run>/`），`ai_index_ledger.sidecar_table` 指向它，只在 `record_index_ledger_success` 那筆交易裡切換；查詢整段持有同一代的租約，GC 只刪沒人用、不是服務中、不屬於進行中工作的代。取代 `rebuild.rs` 的 copy / `.publish` / withdraw / settle，連帶修掉 Windows 覆蓋被 map 住的檔、一次查詢讀兩代、取消的重建在當機後被換上、提交不落盤、settle 遇錯就停、`rows_since` 誤刪更新寫的列。`ai_embeddings` / totals 加 `lineage`（Intelligence schema v2；v0.4.0 已發布，所以是註冊的 migration：一筆便宜的 rename + 建表，之後每批 5 萬列複製，1M / 4M 列峰值 84 / 86 MiB）；開啟時的升級畫面顯示進度。Codex 實作，我審查。
    - 備註：回到還在儲存中的頁面後，改回原來那句會被略過；兩次儲存的回應亂序會讓框退回舊的。一次只送一個儲存、跟存檔的值比（unit test：E2E 排不出這種競爭）。
    - 進階搜尋 Words 的範例字、macOS 選單列（三語，換語言時重建，取代比對英文 "Quit" 的做法）。
    - Insights「最常回來搜的」欄位改名（`topicKey`、`searchCount`）；讀法與合併前同一複雜度，debug 對照不比舊 SQL 慢，14.4M 量測併入 `WORK-INSIGHTS-COLD-READS`。
    - `Hit` 的相等改照排序；`foreground_work` 的測試各用自己的 registry（跟同一個 test binary 的 wipe / restore 測試搶全域清單會 flaky）。
    - 移除沒人用的 Stronghold plugin 與它的 allowlist；tantivy 0.27（同索引格式 7），修掉本週新的 zstd advisory 與 lru 的 allowlist。
  - 不修的：Advanced Search 改 AST（產品決定是 Google 式）、quit 協議重寫（µs 競爭、工作本身當機安全）、semantic fallback 分類、模型 marker 的威脅模型、regex 最常瀏覽的記憶體（已記錄的取捨）、標籤跨頁污染（每頁各自 mount，前提不成立）。引號裡的運算子當字面 → `WORK-SEARCH-QUOTED-LITERALS`。
  - macOS 選單與真 ⌘Q（2026-10-30 手動驗，debug build 包成另一個 bundle id 的 `.app`，46 萬筆合成資料）：三語選單在設定換語言時立刻重建；匯出途中按 ⌘Q，或圖示關著時按關閉鈕，都先問；選不結束就留著；選做完再結束，檔案改成正式檔名的同一秒結束，沒留暫存檔；選現在結束立刻結束、不產生檔案，暫存區下次開啟時清掉、存檔筆數不變；沒有工作時 ⌘Q 直接結束；圖示開著時關視窗只是隱藏。
  - 沒驗到的：Windows 的 mmap / 目錄 fsync 沒實測。
  - 第三輪（2026-10-30）：上面語意索引分代的第二輪修正約 3,300 行，當時只跑了 gate、沒有逐行審，補上兩份獨立審查（遷移與當機復原、並行與 GC），每條對照代碼確認，確認的都先寫會失敗的 Rust 測試再修：
    - GC 在退休舊代時會把服務中的 lineage 整個保留住，同一刻的搜尋或建置以為沒有索引；建置因此開新 lineage、把所有造訪重新 embed。改成 GC 不保留指標指著的代，查詢與建置遇到保留就等它放掉再讀，不再當成沒有或直接失敗（失敗會讓排隊的工作變成「需要人工處理」）。
    - 舊版平鋪索引的搬移：只有 `legacy` 資料夾、沒有平鋪檔時也會重跑，清除過的索引在下次開啟時以空的代回來；v0.4.0 停在中途的 pass 留下比投影多的向量，搬移發布了讀者會拒絕的數量，升級後就沒有語意搜尋。改成只有平鋪檔或搬移開始前寫的註記才搬，發布 plane 本身的數量並先過讀者的驗證；有列卻沒有向量時不發布空的代。清除後的 `legacy` 來源若因為還有搜尋在讀而沒刪掉，下一次更新會拿來接著建、把清掉的向量帶回來：改成只有帳本還帶著復原註記時才沿用 `legacy`。
    - Intelligence v2 遷移：每批用 `COALESCE(MAX(id),0)` 找游標，Turso 不走 MIN/MAX 捷徑，每批掃整張新表，時間超線性；也先複製完整張表才刪舊的，檔案一度有兩份。改成每批在同一個交易裡搬（複製再刪同一段 id），1M / 4M 由 26.5 / 129 s 變 16.4 / 66.9 s。
    - GC 遇到一個壞的舊 `.publish` 資料夾就整輪停掉（只有未發布的開發版會留下）；完整重建後先暖搜尋分組再刪舊列。
    - 狀態：搬好但還沒發布的舊索引算 `legacy` 的列，顯示「向量缺失、需要建一次」，不顯示成從沒建過。
    - 第三輪修正本身又做了一次獨立審查：沒有死結或漏掉的喚醒；它找到的「清除後沿用 `legacy`」「有列卻發布空的代」已修，三個等待的測試改用 test hook 確認真的等了。從未發布的開發版中途升級留下的 v2 資料庫（舊階段名）不支援。
    - 沒修、記進 BACKLOG：`WORK-INDEX-ROW-CLEANUP-OFF-JOB`、`WORK-INTELLIGENCE-MIGRATION-OPEN`、`WORK-TURSO-MINMAX-WRAPPER-AUDIT`。只影響開發版資料的 `rows_since` 時間界線、GC 把建置中的輸出記成 retired（會自己收斂）不修。
    - wasmtime 48.0.8：同日公布的 RUSTSEC-2026-0420 / 0422 / 0423 / 0424。
    - 第四輪（2026-11-01，兩份獨立審查逐條對照代碼，確認的才修）。測試的實際情況：備註框的 unit test 先寫、先失敗、修好後通過；索引的兩個 regression test 是修完才寫的，各自把對應的修法還原時會失敗、放回來會通過（只證明它們抓得到這兩個問題）；Doctor 的版本檢查有 Rust 測試先失敗、也加進 E2E；其餘修法（pointer repair 的暫時錯誤與平鋪指標、failed 保留 lineage、等別的 writer、trash、鑰匙圈、升級失敗的畫面、進階搜尋的減號、語意備註）目前沒有測試：
      - 分代：`serving.json` 的向量數取自來源檔的列數，而 plane 每個 key 只留一筆（torn resume 會留重複 key）；讀者比對不符就拒絕這一代，pointer repair 再把指標清掉，下一次建置開新 lineage 全部重新 embed。改成取 plane 的數，且發布前先用讀者的檢查驗一次。pointer repair 只在檔案確實不在／壞掉／對不上時清指標，暫時讀不到（分享鎖、檔案開太多、磁碟錯誤）只記錄；平鋪格式的舊指標留給開啟時的搬移，不清。重建或 Reset 蓋在部分索引上又停在第一塊，不再用小的那一代取代涵蓋更多的那一代；failed 的工作保留 lineage，Replay 接著做而不是從零；建置遇到別的 writer（開啟後的部分復原在投影）改等而不是讓工作失敗；trash 裡一個刪不掉的項目不再擋住後面的。兩個 regression test：`a_source_holding_a_key_twice_still_publishes_a_generation_readers_accept`、`a_rebuild_stopped_after_one_chunk_keeps_the_partial_that_covers_more`。
      - 備註：存檔中加一個字再刪掉，儲存的回應落地時框看起來像沒改過，會把回應填回去、刪除永遠不寫。改成記「有沒有打過字還沒寫」，不看文字是否等於起點。
      - 改密碼／開關加密後的鑰匙圈與設定改由 worker 在同一個 hold 裡做（`RekeyRequest.rememberInKeychain`）；之前視窗在命令回來後才寫，「做完再結束」可能在那之前結束。鑰匙圈寫不進去時跟以前一樣：改動算完成、設定不動、視窗提醒（`KeychainNotUpdated`），不當成改動失敗。
      - 開啟時的 schema 升級失敗，進度畫面蓋在鎖定畫面上不會消失：失敗也送結束事件。
      - 進階搜尋「任一」欄位開頭的 `-` 會變成排除並拆掉 OR 鏈；「全部」亦同：去掉減號。
      - 語意搜尋連不上嵌入服務時的備註把服務的英文錯誤夾在翻譯好的句子裡：拿掉，原因仍留在給 Ask 的 trace。
      - Doctor 的「存檔格式」檢查除了 Archive 都當成第 1 版，這個 PR 把 Intelligence 升到第 2 版後它就一直報有問題：改成讀已登記的 migration 的最新版本（`MigrationRegistry::latest_version`）。doctor 的 Rust 測試先失敗再過；`upgrade.spec`（0.3.0 的資料夾更新後）加了健康檢查的「存檔格式」要通過。
      - `insights.spec`「一句搜尋在幾個瀏覽器裡是一行」最後兩個斷言仍寫死「台北天氣」，哪一句先搜依 fixture 的 `now` 每天不同（2026-11-01 的 gate 就失敗在這）：改讀 fixture，跟同一個測試前面的斷言一樣。
      - 看過、量過、不改：Intelligence v2 升級第一步的 `COUNT(*)`。本機 release、未加密、熱快取，100 萬列 3–4 ms（`EXISTS` 0.2 ms），Turso 不讀每一列；14.4M 照比例是幾十 ms。冷快取、加密、目標機都沒量。
      - 最後一次審查（Codex，對整個 PR 讀碼、不跑測試；五條，逐條對照代碼驗證；修完之後又請它只看修改的部分，再找到三條，也都確認並修進下面）：
        - 確認並修：failed 的重建保留 lineage 給 Replay，可是 failed 的工作取消不了、清不掉、之後也沒有任何東西改它，它的索引檔就永遠留著（這一輪的 F5 修法帶進來的）。改成保留到它要做的索引被取代為止：之後別的工作的 lineage 在服務同一組 provider / model，或這組 provider / model 在它失敗之後被清掉（ledger 的 `last_cleared_at`，所以別的模型的 Reset 不算、從舊工作重播的 Reset 算）；同一 lineage 之後的更新不算。Rust 測試先失敗再過；取代的判斷另有 unit test。
        - 確認並修：備註／標籤的儲存佇列是每次打開詳情各一條；離開時上一次的存檔還在路上、回來又改，新的先到、舊的後到，存檔留下較舊的那句。改成同一頁同一欄位共用一條佇列（`annotation-writes.ts`），排著的存檔執行時跟共用快取裡的備註比，不跟自己那次打開時看到的比（不然第二次離開前改回原句會被當成沒改）。兩個 unit test 都先失敗再過。
        - 確認並修：備註存檔的回應帶著整份 annotation，等 `cancelQueries` 的空檔裡標籤存檔先落地，備註的舊回應把快取裡的標籤蓋回舊的，標籤欄位接著採用它，下一次加標籤就寫出少了一個的清單、刪掉存檔裡的標籤（這個 PR 讓標籤欄位會採用快取的變化）。改成各自只把自己那個欄位寫進快取。unit test 先失敗再過；標籤欄位的佇列也一起共用。
        - 確認並修：改密碼的「做完再結束」hold 只包住改寫那一段，鑰匙圈設定在 hold 結束後才存，結束可能落在中間。改成 hold 包住到設定存好。沒有測試（從變數的作用範圍就看得出來，E2E 的結束測試只做匯出）。
        - 看過、不改：`hardest_topics_in_range` 讀整個範圍（同上，`WORK-INSIGHTS-COLD-READS`）。
        - gate 抓到的（不是這個 PR 帶進來的，2026-10-04 起就有）：匯入完成、頁面還在重新整理時，匯入仍算在忙，接著檢查下一個檔案會被默默丟掉，卡片停在填好的路徑上什麼也不做（`semantic-index.spec` 的匯入 helper 因此偶發失敗）；重新整理失敗也會把已完成的匯入報成失敗。Takeout 與瀏覽器檔案的匯入都改成匯入回覆後就放開，重新整理放在後面、失敗不影響結果。unit test（`import-runs.test.tsx`，E2E 排不出這個競爭）先失敗再過。
        - 最後再請它只看上面這一輪的修改（Codex，讀碼不跑）：這裡的修正都確認站得住；找到一條，確認但不在這裡修：快取的 app snapshot 十幾處各自讀了就寫、不管先後，兩次讀取亂序回來時舊的會蓋掉新的。匯入不再等重新整理之後，連續兩次匯入也會碰到；其他來源本來就會。存檔不受影響，畫面上的狀態要等下一次變動才對。要所有寫入走同一條有順序的路，進 BACKLOG（`WORK-SNAPSHOT-WRITE-ORDER`）。
      - 看過、記進 BACKLOG：resolve 指標連換四次就放棄（`WORK-INDEX-RESOLVE-RETRY-LIMIT`，現在碰不到）。錯字容忍只做拉丁字母是既定設計（`lexical-recall-v2.md`），不改。
      - 看過、不改：`hardest_topics_in_range` 每頁把範圍內的 query family 讀進記憶體（已量：30 萬 family 1.4–1.6 s，`WORK-INSIGHTS-COLD-READS`）；更新重啟不問（已記 `WORK-QUIT-FOLLOWUPS`）。
    - 推上去後 CI 的 `backup.spec`「Insights 開著時備份，範圍要重讀」失敗，重新整理才看到新造訪。不是這個 PR 帶進來的（2026-10-08 起就有）：Insights 的快取與存下的讀取用 checkpoint 帳本的指紋當鍵，同一次建置的每個階段都用建置開始的時間寫 checkpoint，發布（切換 Insights 讀的資料）時帳本不變；在最後一個 checkpoint 和發布之間讀的範圍，就以同一個指紋被快取，建置標成完成後把備份前的列當成最新的給出去。改成發布在同一個交易裡更新帳本的時間（Rust 測試先失敗）。
    - 第五輪（2026-11-01，ChatGPT 對整個 PR 的審查，五條加一條 PR 組織的意見，逐條對照代碼，確認的才修）：
      - 確認並修：清除語意索引（`clear_only`）開始時把存檔目前的水位記到還在服務的舊索引上，清除失敗、暫停或停下後，舊索引看起來涵蓋了它沒讀過的造訪，「索引過期」的提示不見，備份後的自動建索引也停了。介面沒有地方送 `clear_only`，只有命令本身與測試碰得到。改成 ready 的索引在任何一次建置發布之前都維持 ready、水位與完成時間不動（清除到成功才拿掉指標）。Rust 測試先改、先失敗、修好後通過。
      - 確認並修：開關加密時，要求的「把密碼存到鑰匙圈」跟著新存檔的 `config.json` 一起裝上，鑰匙圈寫不進去時設定已經是開的；下次用密碼開存檔，又因為鑰匙圈存不進去而打不開。改成裝上時帶原本的設定，鑰匙圈存好或清掉了才改設定（只寫這一欄，App Lock 在長時間改寫中鎖上也不擋）；`install_archive` 明確收到要不要記住，不再從設定讀；清除不再先看狀態有沒有鑰匙（讀不到鑰匙圈時狀態也說沒有）。存檔換好之後的步驟不再讓命令失敗（之前 App Lock 鎖上時稽核紀錄那一步會讓視窗說「存檔沒有改動」）；`rekey_archive` 回傳 `RekeyOutcome { snapshot, keychainFailed }`，視窗照它提醒，不從快照的鑰匙圈狀態猜（舊鑰匙還在時猜不出）。Rust 測試先寫、先失敗、修好後通過；視窗那邊沒有測試。
      - 驗證時另外找到並修（不是這個 PR 帶進來的）：設定開著「存到鑰匙圈」時，用密碼開存檔要先把鑰匙存進鑰匙圈，存不進去就整個打不開。改成記錄後照樣打開。測試先寫，第一版失敗在 owner lock 而不是鑰匙圈（測試本身的錯）；改正時修法已經在了，所以是把修法還原確認它失敗在鑰匙圈的錯誤、放回來通過。
      - 文件改、程式不改：問題開著、工作已經做完時再按一次結束，程式照第二次的要求結束；模組說明與 `desktop-command-surface.md` 寫的是「回到前面」。問題上已經寫著沒有東西在跑，再結束一次就是要結束，改文件。
      - 看過、記進 BACKLOG：引號裡看起來像運算子的字（`"site:x"`、`"-foo"`）仍當運算子（`WORK-SEARCH-QUOTED-OPERATORS`）。parser 的規則早於這個 PR，進階搜尋讓它更容易碰到，`words-query.ts` 寫明了、預覽顯示實際的查詢。
      - 不採納：「head 上只看得到 Vercel」不對，GitHub 的 `strict-check`（Ubuntu 上完整的 `bun run check`）在兩個 PR 的 head 都過了；Windows 確實沒跑。拆成六個 PR 是用戶的決定，不在這裡做。
      - 修完後請 Codex 只看這一輪的修改（讀碼不跑）：三條，都確認並修。(1) 改寫途中 App Lock 鎖上，最後組快照（`load_unlocked_config`）失敗，命令仍回錯誤、視窗說存檔沒改；改成讀不到就回 `snapshot: null`，解鎖時視窗再讀。沒有測試（要在改寫中途鎖上）。(2) 原生的鑰匙圈刪除把錯誤吞掉，拒絕刪除也回報成功，而視窗不再猜之後就沒有提醒；改成只有「本來就沒有」算成功（也影響設定的開關與刪除所有資料：後者會留下標記重試）。沒有測試（測試用的鑰匙圈本來就回報錯誤，原生的拒絕在測試裡做不出來）。(3) 無條件清除讓還原、升級、搬移匯入在鑰匙圈讀不到、又不需要記住時變成失敗（存檔其實已經裝好）；`install_archive` 改收 `KeychainAfterInstall`（`Key` / `Nothing` 由改密碼與開關加密的要求決定，`AsSaved` 給沒人要求改的路徑，照以前只清看得到的鑰匙、清不掉只記錄）。還原的測試先寫、先失敗。
      - 之後另外加的保護（用戶轉來的提醒）：Rust 測試的鑰匙圈服務名稱預設是已安裝 app 的 `com.yi-ting.pathkeep`，`bun run check` 跑 `cargo test` 時沒有檔案模擬的鑰匙圈，測試自己沒設就存或清封存鑰匙會改到真正的那一項。逐一看過所有碰得到鑰匙圈的測試（`vault-platform`、`vault-worker`、桌面 crate；看測試本身直接呼叫的，沒有追到每一層 helper），目前沒有這樣的測試。`.cargo/config.toml` 的 `[env]` 讓 cargo 啟動的每個程序用 `com.yi-ting.pathkeep.dev`；`vault-platform` 加一個測試，用到已安裝 app 那一項就失敗（把設定拿掉時失敗過）。
    - 第六輪（2026-11-02，ChatGPT 對整個 PR 的審查，六條加 Windows 與 PR 組織的意見，逐條對照代碼，確認的才修）：
      - 確認並修：還原、升級、搬移匯入在存檔已經換好之後，鑰匙圈不肯存鑰匙（設定說要記住）仍讓整個命令回錯誤，視窗說還原失敗，使用者會在已經裝好的存檔上再還原一次。上一輪的 `KeychainAfterInstall::AsSaved` 只顧到了清除。改成這條路徑存不進去也只記 log，跟用密碼開存檔一樣；首頁本來就會提醒「設定要記住密碼，鑰匙圈裡卻沒有」。只有改密碼、開關加密這種使用者要求改鑰匙圈的才回 `KeychainNotUpdated`。Rust 測試先寫，修法還原時失敗、放回通過。
      - 確認並修：換了 embedding 模型、新索引還沒建好時，搜尋讀的是上一個模型的索引，History 結果下面那行卻用新模型的數字：「e2e-embed · 已索引 0 個頁面」；`ready` 也看新模型的服務能不能用。`AiIndexStatus` 加 `serving`（服務、模型、造訪數、最後更新、是不是選中的那個），`ready` 看 serving 索引；其餘欄位仍是選中的索引，給 Settings。History 只在 serving 就是選中的索引時才說過期。數的其實是造訪（每筆造訪一列），三種語言的「頁面」改成「造訪」。換模型的 E2E 加檢查。
      - 確認並修（不是這個 PR 帶進來的）：History 的搜尋命令與 Ask 不管 AI 和語意搜尋開關，照樣找 embedding 服務、讀它的金鑰、把查詢送去；只有 History 的模式切換把語意搜尋藏起來。相關頁面、相似搜尋、搜尋分組自己會檢查。改成它們共用的 `selected_optional_embedding_runtime` 先過 `ensure_ai_capability_enabled(SemanticIndex)`，關著就沒有服務、只用字搜。E2E 關掉語意搜尋後直接呼叫命令，假服務收不到請求。
      - 確認並修：`WORK-SEARCH-QUOTED-OPERATORS` 這次做掉（上一輪記進 BACKLOG；審查說進階搜尋讓它成了這個 PR 交付的一部分，同意）。token 記下第一個引號的位置：從引號開始的整個 token 是字面片語，兩個 parser 一起改；引號接在運算子或 `-` 後面只包運算元，原來的寫法意思不變。表單把看起來像運算子的字和單獨的 OR 加引號；三個字詞欄位打的 `-` 照舊拿掉。Rust 每個運算子 × 三種寫法 × 兩個 parser 的表格測試，TS 每個運算子 × 四個欄位。Insights 連結把標題原樣當查詢的另記 `WORK-INSIGHTS-TITLE-QUERY`。
      - 修完後請 Codex 只看這一輪的修改（讀碼不跑）：兩條，都確認並修。(1) History 開著時新模型的索引建好，畫面上還是舊索引的結果，那行字卻改說新模型：語意結果的快取鍵沒有 serving 索引。改成鍵裡帶 serving 的服務、模型與最後更新，換代就重查（增量更新發布新的一代時也會重查）。沒有測試（要在 History 開著時等一次建置完成）。(2) `serving` 的說明寫「沒有完整索引時不存在」，實際上會退回選中模型的部分或空索引；改說明。
      - 本機完整 `bun run check`（2026-11-02，(1) 之前的 commit，那一處只差前端的快取鍵）：Rust 91 組、E2E 121 全過；最後的 commit 由 #18 的 gate 一起跑。
      - 看過、不改：改密碼時鑰匙圈存好、設定卻存不進去（審查要持久化的 reconciliation 標記）。設定寫不進去是磁碟或權限壞了，整個 app 都會出問題；現在記成警告顯示，首頁的鑰匙圈提醒也看得到不一致。為這個加一套收斂機制不划算。
      - 看過、做不到：Windows 上實測 mmap、rename、刪資料夾與 GC。這台是 macOS，CI 只有 Ubuntu；CI 加不加 Windows runner 由用戶決定。拆 PR 仍是用戶的決定。
    - 第七輪（2026-11-03，ChatGPT Pro 對 PR 16 的審查，三條加一條 main 就有的；逐條對照代碼，每條先找根因再修）：
      - 確認並修：History 那行「已索引 N 次造訪」讀的是 lineage 的計數，增量更新每存一批就先加，發布新索引之前、或更新中途停掉之後，數字比搜尋實際讀的那份多。serving 的時間與 watermark 本來就只在發布時寫，只有筆數不是，根因在這裡：建 generation 時把它涵蓋的造訪數寫進自己的 `serving.json`，status 讀這個；v0.4.0 搬過來的沒有這個數，退回 lineage 的。Rust 測試讓更新在最後一道 barrier 失敗，rows 已存、serving 仍是 3，修之前是 4。
      - 確認並修：鑰匙圈不肯存新鑰匙時，原本那一項照樣留著；還原之後那可能是被換掉的存檔的鑰匙，什麼都打不開，首頁看到有一項就不提醒。審查只指出還原這條路；用密碼開存檔、設定裡存鑰匙都走同一個 `store_data_key_in_keyring`，根因在那裡：存不進去時，那一項不是這個存檔的鑰匙、也不是打得開它的舊版密碼，就刪掉，是這個存檔的就留著。沒有照審查另加警告 UI：首頁的提醒和下次問密碼本來就在說這個狀態，現在說的是真的。測試鑰匙圈加「拒絕寫入、仍可讀與刪」，測試先寫，修之前失敗。
      - 確認並修：進階搜尋表單用正則近似後端分詞，片語裡跳脫的引號會提早結束片語（「任一字詞」變成三個 OR，「不包含」排除三個字），詞中間的引號、`-"…"` 也和後端不同。`fieldTerms` 改成照搬 `tokenize_query` 的狀態機，空白用 Unicode White_Space（和 Rust 的 `is_whitespace`、`trim` 同一組，JS 的 `\s` 少 U+0085、多 U+FEFF）。TS 表格測試加這幾種寫法；Rust 測試把表單寫出的跳脫片語交給兩個 parser，讀回一個片語、排除一個片語。
      - 確認、記進 BACKLOG（main 就有）：造訪內容變了（例如事後加上摘要）重新 embedding 之後，`.pkmap` 仍指著舊內容，`take_unmapped` 不替已有映射的造訪換 key。讀碼確認，還沒寫測試：`WORK-SEMANTIC-REMAP-CHANGED-CONTENT`。
      - 看過、不改：`store_rows.rs` 長 SQL 的可讀性（審查自己說不擋合併）。
      - 修完後請 Codex 只看這一輪的修改（讀碼不跑），與 #18 一起：一條確認並修（上面空白那句），一條不改：初次建置在向量與映射 fsync 之後、資料庫還沒 commit 時當掉，開啟時的部分恢復會發布那份映射，記下的筆數少了那一批。改之前讀的也是同一個 lineage 計數；續跑把那一批存進去、再發布時就對了。改用映射檔自己的筆數更糟：映射只增不刪，撤銷匯入之後被清掉的造訪還在裡面，會一直多算到下次整個重建。
      - 本機完整 `bun run check`（2026-11-03，#18 這一輪最後的 commit，含 #16 的全部修改）：Rust 91 組、unit 102、E2E 122 + 8 全過；最後一段 E2E 的 1 個在 gate 裡沒起來（隨機選到的 bridge 埠 44438 正被別的程式占著），單獨重跑通過。
    - 第八輪（2026-11-05，ChatGPT Pro 對 PR 16 的審查：一條搜尋、CI 紅燈，其餘接受；逐條對照代碼，先找根因再修）：
      - 確認並修：錯字回退會掉字。`javascrippt react OR vue` 找不到有 Vue 的頁（`vue` 太短，從 OR 裡消失），`ruste go OR js` 找到只有 Rust 的頁（整個子句被刪）。審查只看到 OR；根因更底下：錯字檢查是另外造的一份縮水查詢，只留下能打錯的字，到最頂層才跟精確比對合併。同一個根因還有審查沒提的：不在 OR 裡的字被黏成一個字串，所以 `typescript api` 找到所有 TypeScript 頁（改動把 `api` 刪掉了）、打錯的查詢只能照輸入的順序找到、旁邊有中文就整個不回退，引號片語在 OR 旁邊也能靠錯字距離比中。`FuzzyQuery` 改成跟查詢同形的一棵樹，每個字都在裡面，照精確比對或在改動次數內比中；索引候選和頁面檢查都讀這棵樹，不會再各說各話。不在 OR 裡的字有兩種讀法：各自比，或黏成一個字共用改動次數（`rust tokoi`、`face bok` 靠這個，拿掉就是回歸），改動次數小於最短的字。測試先寫，先在舊代碼上跑過；代價：多字的錯字查詢、以及拼對但查無結果的多字查詢，現在多半要走完所有頁（一個字本來就這樣），舊的整段 trigram 預篩省不到了。檢查本身不再每個視窗配置字串，單頁較便宜（一個字 56 → 17 µs、兩個字 102 → 48 µs，合成資料、本機、不含讀資料庫），但舊預篩在真實資料上省多少沒量過，總時間可能變長。search benchmark 加了 `typo-word`、`typo-words`、`no-match-words`，下一次 14.4M 實測一起量。
      - 確認並修：CI 的 audit 紅燈是 `RUSTSEC-2026-0429`（zip 4.6.1）。只有 updater 帶進來，走到的只有簽章驗過的 Windows 更新包，加例外站得住；但 allowlist 寫的「上游還沒有 zip 9 的版本」10-28 就過期了。`tauri-plugin-updater` 2.14.1 用 zip 9，要 Tauri 2.12：升上去，四條 zip 公告與五條 `unic-*` 的 allowlist 一起拿掉。audit 排在後面的 `async-executor` 1.14.0 被 yank，也升了（只修 zip 下一輪 CI 還是紅）。`fxhash` 的理由過期了，現在經 `scraper` 進來，改寫並記 `WORK-SCRAPER-LATEST`。E2E 走 bridge 不開真視窗，另外在沙盒起了 debug 版確認原生視窗與畫面正常。
      - 看過、不改：`store_rows.rs` 長 SQL 的可讀性（審查自己說不擋合併，第七輪也這麼判）。其餘上一輪的修法審查都接受了。
      - 修完自己再看 diff 找到一條：改動次數用去掉標點後的 token 算，`e-comerce` 被當成 `e` 和 `comerce`，改動歸零，舊版找得到的找不到了。改成看使用者打的字，測試先失敗再修。
      - gate 抓到的（不是這一輪帶進來的，語意索引分代那個 commit 起就有）：`fresh_execution_settings_protect_a_complete_fallback_from_a_failed_new_model` 的假服務把 listener 設成非阻塞，macOS 上 accept 出來的 socket 會繼承，請求還沒到時 read 立刻回 `WouldBlock`，不等 read timeout；機器忙才碰得到，Linux 的 CI 看不到。accept 之後改回阻塞。獨立小程式確認：不改回 2 µs 就 `WouldBlock`，改回等 197 ms 讀到請求。
      - 請 Codex 只看這一輪的修改（讀碼不跑）：依賴升級沒有確認到的問題；一條確認並修：索引的 trigram 保留重音、檢查把重音折掉，`deja vo` 找 `Déjà vu`，縮小改動次數之後候選集以為一定有共同 trigram，把舊版找得到的頁篩掉了。候選集改回看字長的完整改動次數，跟舊版相同。夠長的目標在重音很多的頁上本來就會漏，不是這個 PR 帶進來的，記 `WORK-SEARCH-ACCENT-GRAMS`。`rand` 的理由少寫 `tantivy-columnar`，補上；`paste` 另經 `simba` 不採納（`simba` 只在 lockfile，`cargo tree` 沒有它）。
      - 本機完整 `bun run check`（2026-11-05）：#16 Rust 91 組、unit 102、E2E 122 全過；#18 這一輪最後的 commit（含 #16 的全部修改）Rust 91 組、unit 102、E2E 123 + 8 + 1 全過。`audit:rust`、`deny:rust` 不在 `check` 裡，兩個 head 另外跑過。
    - 第九輪（2026-11-05，ChatGPT 對 PR 16 的審查：兩條生命週期、一條效能門檻；逐條對照代碼，先找根因再修）：
      - 確認並修：serving 的檔案暫時讀不到時，建置當成沒有索引，開新 lineage 把全部造訪重新 embedding（修之前的測試：3 筆全重做）。指標修復本來就留著指標，但建置問的是 `resolve`，它替讀者回答「現在讀不讀得到」。建置只讀自己的來源，不讀 serving 的檔案，所以改成照指標決定 lineage（`pin_serving`），沒有照審查開一個「暫時不可用」的狀態、讓工作失敗：那樣一個暫時的錯誤就要等人手動重跑，這裡根本不需要失敗。
      - 同一個根因還有審查沒看到的，有的更糟：`identity.json` 暫時讀不到就當沒有，續跑的工作刪掉自己的來源，v0.4.0 的來源也會被新 lineage 取代；這兩條測試先失敗再修。Codex 再找到：比較部分索引大小時讀不到算 0，小的會取代大的；`Path::exists` 查不到時回「沒有」，指標被清、identity 被蓋成無效、map 被截斷。現在只有檔案不見或損毀才算沒有，會清除、覆蓋、截斷的判斷改用 `try_exists`。`exists` 這幾條在本機磁碟上很難碰到，留著是因為改法沒有多餘的代碼。
      - 確認並修：關閉時 lease 直接 return，連 writer 都不釋放，等它的建置永遠睡著，手上拿著整個 process 共用的索引閘。App Lock 在同一個 process 裡關閉再重開 Vault，所以索引工作會停到重啟 app（修之前的測試：逾時）。崩潰後部分恢復與續跑的工作正好碰同一個 lineage，不算罕見。現在 lease 一律釋放，等待也會被關閉打斷，`stop_reaper` 經過 registry 鎖再通知，不會錯過正要睡的建置。
      - 這個修法會打開新的窗：關閉等 collector 時 store 還開著，提前結束的工作會被標成 failed、等人手動重跑；投影被關閉取消本來也有這個窗。關閉中的失敗現在不改工作狀態，下次開啟排回去，跟 quit 一樣。
      - 效能門檻：多字錯字確實多半走完所有頁，但「base 靠 trigram 省掉」在量到的資料上不成立。14.4M 造訪、2.9M 頁、4 vCPU / 8 GB、同一台 VM 交替跑兩輪：精確搜尋不變（1.00～1.04 倍），錯字 head 全部較快（一個字 143 → 92 s、兩個字 149 → 139 s、拼對沒結果 140 → 116 s），兩個字 base 找不到那一頁、head 找得到。走訪中取消 26 ms 內，小寫入中位數 0.6 ms，記憶體 165 MiB 內。第一次分開兩台 VM 量，精確搜尋像是慢了三成；沒改過的種子、重建、備份也慢三成，才知道是機器不同，同一台重量才算數。合成頁面讓舊的 trigram 篩選省不到東西，真實資料上省多少沒量。沒有改候選集：絕對時間仍長，但不是這個 PR 帶來的，記 `WORK-SEARCH-TYPO-WALK`。benchmark 加了文件數、CPU、讀取量、取消與寫入等待（`research/2026-11-typo-walk-benchmark.md`）。
      - 看過、接受：`query.rs` 的註解確實說過頭，「候選和檢查不會不一致」改成這是每種目標各自要守的承諾。審查列的已知項目都在 BACKLOG，不重複算。
      - 確認、記進 BACKLOG（main 就有）：標籤存失敗時退回的可能是舊清單，下次編輯會蓋掉別處存好的標籤。讀碼確認，還沒重現：`WORK-TAG-SAVE-FAILURE-STALE`。
      - 請 Codex 只看這一輪的修改（讀碼不跑）：四條同根因的（上面已列）、一條 benchmark 的（走訪可能已經結束卻算成走訪中，現在回報），都確認並修；`pin_serving`、鎖的順序、每個等待、工作狀態都查過沒問題。
      - 本機完整 `bun run check`（2026-11-05）：#16 Rust 91 組、unit 102、E2E 122 全過。#18 Rust 91 組、unit 102；E2E 第一次 3 個失敗、18 個沒跑到，同一份代碼重跑 123 + 8 + 1 全過。失敗的都在解鎖與密碼路徑，那段時間走密碼的測試慢 5～13 倍，其他不慢，重跑回到平常的時間；原因沒查到。
    - 第十輪（2026-11-08，Claude Code 的 `/code-review`（high）對整個 PR，十條；逐條對照代碼，確認實際觸發得到、找到根因才修）：
      - 確認並修：存檔還沒有造訪時開語意搜尋（瀏覽器設定檔是空的，或 onboarding 跳過第一次備份再選本機語意搜尋），建置成功、發布一代沒有向量的索引，Settings → AI 卻用紅字說「索引不完整。請重建索引來修復。」，History 說語意索引現在不能用；重建只會再做出同樣的空索引。審查報的是清除（`clear_only`）之後同樣的錯，介面沒有地方送清除。根因在判斷「向量缺失」：把 ledger 有 `last_indexed_at` 當成這個索引應該有向量，而清除和沒有東西可嵌入的 pass 也會寫這個時間（分代那個 commit 帶進來的，main 只看列數）。改成只看確實的證據：lineage 有列，或 ledger 帶著復原註記（指標指的那一代遺失、v0.4.0 的索引等著搬）。新的 E2E `semantic-empty-archive.spec`（wipe 之後的空資料夾、一個沒有歷史的 Chrome 設定檔）修之前失敗在「Nothing indexed yet.」（畫面是那句紅字），修之後通過；它接著備份第一次造訪，確認索引自己補上、History 用語意找得到，最後照使用者的方式刪掉資料，`upgrade.spec` 照樣拿到空資料夾。遺失的一代修好指標之後仍要報向量缺失：`unavailable_generation_degrades_status_and_search_and_cannot_authorize_gc` 加了這條斷言，把修法的復原註記那一半拿掉時它失敗。
      - 確認並修（main 就有，`WORK-REGEX-NEXT-PAGE-REWALK`；一開始判成早於這個 PR、留在 BACKLOG，用戶 2026-11-08 說 #18 沒修就是這個 PR 的責任）：regex 的下一頁把掃描重設到起點，每一頁都重讀整個 archive。審查只看到「最常瀏覽」的走訪；根因是第一頁讀完、每頁的鍵都定了之後，掃描只留下當頁，所以時間排序的走訪也一樣，有字面片段的候選讀取也一樣（片段很常見時，例如 `https`，候選幾乎是全部的頁）。改成後面的頁接著第一頁讀到的：候選讀取（各種排序）與「最常瀏覽」的走訪留下一百頁的鍵（顯示的這一頁和後面的；History 每頁 100 筆時約 1 MB），下一頁直接排、一次造訪都不讀；用完了才重讀一次來源，略過已經顯示過的頁，再留下一百頁。第一版把每個符合頁的鍵留到 session 結束，常見的樣式在 History 開著時最多佔約 170 MB（另一個審查提出）；改成一百頁，限的是記憶體，不是結果，每一筆都翻得到。「最常瀏覽」的走訪走完時也把計數佔的記憶體還回去：`retain` 只丟掉內容、不還記憶體，main 就這樣，一直佔到 session 結束。時間排序的走訪不留，下一頁從游標的時間接著走（那個時間要重讀：時間相同的頁照 page ID 排，走訪卻照 visit ID 遇到它們），走過這一頁最後一個鍵就停，再用一個查詢數這一頁各列的造訪次數。總數照第一頁算的，不再每頁歸零重算。E2E：`search-builder.spec` 在 History 把 regex 搜尋捲到底，每個符合的頁出現一次、順序對、造訪數對；最新的在前與最常瀏覽，走訪每次造訪與只讀有那個字的頁兩種都跑（fixture 107 頁，兩頁結果；鍵用完要一萬多筆符合，交給 Rust 測試）。讓下一頁從游標那一列重新開始時，它在最常瀏覽那份清單抓到第 100 列重複。測試先寫（`regex_paging_tests`）：各頁接續第一頁的測試在舊代碼上就過（重讀雖慢但結果對），讀取量的測試在舊代碼上失敗（第二頁又讀了全部 308 次造訪）；八種寫錯的版本（跳過游標那個時間、走到最後一個鍵的時間就停、不補數造訪次數、鍵用完不重讀、丟掉鍵時沒記下、重走時沒忘掉遇過的頁、重讀時疊在剩下的鍵上、走完不還記憶體）各放回一次，測試都失敗。「重讀時疊在剩下的鍵上」只會讓某一頁少幾筆，所以測試改成檢查每一頁的筆數，並加了鍵剛好在最後一整頁之前用完的情境。14.4M 上時間排序走訪的後面一頁要多久，沒有量。
      - 確認、記進 BACKLOG（main 就有，2026-10-04 前端改版起）：app 裡沒有清除語意索引的入口。舊前端的 Clear index 沒有帶過來，語意搜尋關掉之後索引的檔案（14.4M 時 4–59 GB）只有「刪除所有資料」刪得掉；移除服務也要等下一次索引工作才刪，內建模型的索引連這條路都沒有。功能文件仍要求清除入口，要不要加回來、放在哪裡由用戶決定：`WORK-SEMANTIC-INDEX-CLEAR-ENTRY`。加回來時不會再碰到上面那個錯：清除後的狀態已是 `empty`。
      - 看過、不改：
        - 停下的首次填補在工作結束前同步投影、取消也不中斷（`publish_partial`）：設計文件明定停下時投影一次、取消也保留部分索引；投影期間心跳照送，工作不會被當成卡住而被別人接走。
        - 語意路徑讀檔出錯時備註說「語意索引是空的」：只有 I/O 錯誤或檔案損毀碰得到；第一輪已決定不做 fallback 的錯誤分類。
        - 開啟存檔時同步跑 GC：設計文件明定（只做目錄與標記，開啟時清 trash）；在這台 Mac 實測刪一個 4.2 GB、generation 大小的資料夾要 0.18 s，不是審查說的幾秒到幾十秒。
        - 每個索引工作跑三次 GC：每次只看目錄與一個 lineage 一行的 totals，不隨造訪數增加；三次各有用途（建置前回收空間、直接執行的建置自己清、工作定案後回收取消的 lineage）。
        - status 讀 `serving.json` 失敗就當成舊版文字：同一個 lease 剛在 `resolve` 讀過這個被 pin 住、不會改的檔，要在幾微秒內碰上暫時的讀取錯誤。
        - 模型的驗證標記寫不進去時，每次快照都重算 SHA-256：main 每次快照都無條件重算，這個 PR 已改成標記不符才算。
        - `hardest_topics_in_range` 每頁讀整個範圍：main 的 SQL 用時間索引、照 member_count 排序，LIMIT 之前一樣讀完範圍；已量，記在 `WORK-INSIGHTS-COLD-READS`。
        - `text_format_is_outdated` 沒用到的 `provider` 參數、status 裡另一份同樣的判斷：整理，不是錯誤。
      - 本機完整 `bun run check`（2026-11-08，這一輪的全部改動）：Rust 91 組、unit 102、E2E 124 全過。前一次 gate 的 E2E 在 `move.spec` 失敗：Playwright 預設整個測試兩分鐘，機器忙時光匯出就要 72–81 s，這一輪之前的代碼（`e3332e95`）也這樣失敗過一次；測試自己的等待加起來近九分鐘，改成給十分鐘，跟 #18 的改法一字不差，#18 rebase 時那份會消掉。那幾次 import-stop 與 takeout-continue 也比舊代碼慢，最後一次全套跑起來比舊代碼的兩次都快，是機器的負載，不是代碼。

- [x] **WORK-GATE-2026-10-25** — 先讓整合分支 `feat/search-sort-builder` 過完整 gate，再合 main（2026-10-25 晚上的 gate 在 E2E 的 change 專案連鎖失敗，restart 之後沒跑）
  - 2026-10-25 16:13 在 Modal（Linux，8 vCPU / 32 GB，閒著）跑完整 `bun run check` 過了（合併換上之前的整合分支）；合併換上與它的修正、整理成 PR 分支 `feat/2026-10-25-search-and-index` 之後，17:14 再跑一次也過了（Rust 91 組、E2E 119 過、1 跳過）：JS 檢查、build、fmt、clippy、Rust 測試 91 組全過（含 `the_block_cache_bounds_memory`）、desktop bridge、release check；E2E 118 過、1 跳過（`schedule.spec` 在 Linux 上本來就跳過），restart 之後的專案（`quit-during-work.spec`、`semantic-index.spec`）都跑到了。晚上本機的連鎖失敗是負載造成的。
  - 中途修了一個測試自己的錯：`insights.spec.ts:628` 寫死 Work 設定檔（`chrome:Profile 1`）先搜「台北天氣」，但 fixture 依 `now` 產生，哪一句先搜每天不同（併在 `2351ba22`）。
  - Linux gate 不涵蓋 macOS 才有的部分（Keychain、launchd、`schedule.spec`）；發布前仍要在 Mac 上跑一次。

- [x] **WORK-FRONTEND-REDESIGN-2026-10** — 用新 prototype 整個替換前端（用戶 2026-10-02 指示）
  - 讀先：
    `docs/design/prototype-2026-10/`（prototype HTML + 截圖；用 `python3 -m http.server` 開）
    `AGENTS.md`（測試規則：E2E 為主、不跑 mutation、不強制 coverage）
    `docs/architecture/desktop-command-surface.md`
    `docs/plan/program/quality-matrix.md`
  - 用戶要求：
    - 新前端用 shadcn，盡量用 pre-built components；charts 用 evilcharts（`npx shadcn add @evilcharts/...`，Recharts）；heatmap 若前者沒有，用 amicro mono-charts，視覺風格要一致。
    - prototype 缺的東西順手補上；後端 dead code 順手刪；IPC / 卡頓問題看到就修或記錄。
    - E2E 為主，每次 E2E 產出可驗證、可重現的 artifact。
  - 步驟：
    - [x] 0. 分支、prototype 存進 `docs/design/prototype-2026-10/`
    - [x] 1. 改 gate：刪 mutation / coverage gate，AGENTS.md 加新規則，quality-matrix / TESTING 改寫，E2E artifact 設定
    - [x] 2. 後端：補齊前端已在呼叫的命令、IPC 性能修復、刪死命令，結論寫進 `docs/architecture/`（`desktop-command-surface.md` §2026-10、`ipc-performance.md`）
    - [x] 3. 新前端地基：tokens、窗口外殼 + nav rail、i18n、主題、shadcn 組件、數據層
    - [x] 4. 頁面：Home ✓、History ✓、Insights ✓、Ask ✓、Backup ✓、Lock ✓、Command palette ✓、Onboarding ✓（`bun run dev:demo -- --first-run --fresh`）、Settings ✓（General / Security / AI / Storage / About）
    - [x] 5. 刪舊前端殘留和沒人用的後端命令（32 個 intelligence 讀取命令依用戶決定保留給 Insights）
    - [x] 6. E2E：`bun run test:e2e`，在真 Rust 後端上全綠（first-run → read → change → wipe），產物在 `artifacts/e2e/`；2026-10-04 補 Security 時是 10 條場景
    - [x] 7. 文檔同步（features / design / architecture）、`bun run check` 全綠（語意索引那條 E2E 修好後，68 條全過）。CHANGELOG 等整個 block 收工。
      - 2026-10-10：把 `docs/design/` 四份、`docs/features/` 與 `desktop-command-surface.md` 逐條對照現在的程式，找到的都核對過再改：開機順序（升級在解鎖之前）、鎖定畫面其實有 Touch ID 與「忘記密碼？」、Ask 沒有服務時清單照樣在、Insights 的範圍與 drill-in、Home 的熱力圖與主題連到 Insights、Background work、History 串流搜尋與「N+ 頁」、語意搜尋的篩選在後端、瀏覽器檔案匯入也能復原、連結預覽是預設開的另一個設定、備份後洞察自動更新、reduced motion 與不確定進度已補、毛玻璃與字型 token、哪些讀取命令現在有畫面在用。v0.4 沒做到的已定案要求在原處標明，列進 BACKLOG `WORK-REDESIGN-SPEC-GAPS`。順手修了兩個：從某個範圍點進 day 再按「← 洞察」會回到全部時間（day 的連結現在帶著範圍，`insights-drill.spec` 驗回到 30 天）；掃描失敗的提示叫人去「Settings → General」看記錄檔，記錄檔在 About。
      - 用戶 2026-10-10 決定：定案文檔要求、v0.4 沒做的都補做（下面 8–10）；備份間隔照 v0.4，改文檔（11）。
    - [x] 8. Home 的警告（`archive.md`：鑰匙圈不能用、App Lock 與忘記密碼的風險、加密卻沒存密碼、自動備份失敗或逾期，Home 與 Settings 都要看得到，並直接連到修的地方）。平常什麼都不顯示，有事才出現一列。E2E。（2026-10-10，`home-alerts.spec`；排程器另加「已經停了」：系統超過三次檢查都沒啟動 PathKeep。）
    - [x] 9. 洞察卡的 evidence 數量與「問問 Ask」（`intelligence.md`「V1 洞察顯示契約」）：每張卡的 ⓘ 寫出它依據的筆數（造訪、搜尋、天數），有 AI 服務時卡片可以把它的問題連同範圍帶進 Ask。E2E。（2026-10-10：`insights.spec` 驗自訂範圍的 Top sites 與常搜尋等於 KPI 列，`ask.spec` 驗「問問助理」帶著問題、沒送出。用戶同日決定改成每張卡自己的數、用它自己的單位：它看過的全部資料，不是列出的幾列，所以看同一批資料的卡寫同一個數。熱門網站是不含搜尋的網站造訪，習慣是有瀏覽的天數，搜尋類卡是搜尋或 search trail，搜尋最後到了哪裡只看有打開網站的搜尋，路線是 session；數字跟兩批讀取一起算、存進快照（快照格式 v4），全部時間打開不再數。`insights.spec` 照 fixture 手數熱門網站、習慣，以及全部時間的 trail 與有打開網站的搜尋。）
    - [x] 10. Settings → AI：新增 OpenAI 相容的 embeddings 服務給語意搜尋用（含連線測試），既有的 AI 服務可以就地編輯（名稱、位址、模型、金鑰）。E2E（`semantic-index.spec` 改用介面設定服務、`ask.spec` 編輯服務）。（2026-10-10：`semantic-index.spec` 用介面加服務，`ask.spec` 編輯金鑰。）
    - [x] 11. 備份間隔照 v0.4（每小時 / 6 小時 / 每天 / 自訂，1 分鐘到 30 天，onboarding 預選每小時）：寫 trade-off 文檔、改 `archive.md`；新安裝的 config 預設也改成每小時（現在 72 小時）。（2026-10-10，`docs/design/backup-interval-tradeoff.md`。）
  - 已知缺口（2026-10-02 盤點）：
    - ~~前端呼叫但 Rust 沒註冊的命令~~：已補（`load_source_stats`、`get_url_detail`、`preview_wipe_all_data` / `wipe_all_data`），Tauri 與 dev bridge 都有。
    - ~~開機時啟動、選單列圖示~~：已做（用戶 2026-10-02 決定補做）。macOS 實機看過；**Windows / Linux 的 tray、登入啟動、語言偵測從沒編譯過**。2026-10-02 已推上遠端並手動觸發 CI 與 Platform Native workflow；編譯過了之後仍要在實機上點過一次。
    - ~~IPC 性能問題~~：已修並量測（14.4M：History 列表第一頁約 26 s → 1.9 ms；加密 `app_snapshot` 237 → 97 ms），見 `docs/architecture/ipc-performance.md`。剩下：常見詞的關鍵字搜尋第一頁 14.4M 約 1.1 s；`app_snapshot` 每次查 keychain 未量測。
    - 「刪除所有資料」會保留已安裝的自動備份排程。用戶 2026-10-02 決定：刪除時一併移除排程。已做。
    - ~~前端 `HistoryQueryResponse` 型別（`src/lib/types/archive.ts`）缺 `totalExact`~~：已補（2026-10-10 確認）。
    - 30 多個前端未用的 intelligence 讀取命令：用戶 2026-10-02 決定保留，留給 Insights 之後擴充（清單見 `desktop-command-surface.md` §2026-10）。`vercel.json`（browser-only 預覽站）已刪。
    - 打包時 Recharts 被併成一個名叫 `heatmap` 的 546 kB chunk（Home 和 Insights 共用、lazy load），不算問題。
  - 2026-10-02 試跑時記下、還沒修的：
    - [x] Turso area 3 搜尋後端：`vault-search` 覆蓋所有匹配頁面，按相關度、符合篩選的最新可見訪問、page id 排序；沒有 25,000 頁窗口、由新到舊退路、match-set cache 或準備階段。owner indexer 消化 durable outbox，重建期間保留可用的舊索引，首次建立時每個回應都帶覆蓋狀態。Tauri / worker / dev IPC 提供 session、漸進結果與精確計數、游標及取消。前端 channel 接線由用戶處理。契約：[search.md](../architecture/search.md)；各上限、失效模式與測試移植：[驗收記錄](../architecture/research/2026-10-search-integration-validation.md)。
    - [x] Turso 遷移區塊 1–6 全部完成（2026-10-07）：寫入、讀取、搜尋、Insights / AI / agent、維護與 SQLCipher 轉換、舊格式程式碼收進轉換器。審查找到的問題與修復狀態在 [turso-review-ledger.md](turso-review-ledger.md)，未完成項目見清單。
    - Regex、模糊搜尋、AI 候選、code mode、命令面板、MCP 與搜尋匯出不再截斷覆蓋；原有標註 API 上限由 area 1 的完整游標分頁處理。14.4M 訪問 / 2.9M 頁面的加密 owner 路徑量測、cold / warm 定義、RSS、備份競爭和清理證據見 [benchmark](../architecture/research/2026-10-vault-core-search-benchmark.md)。時間軸與其他 read models 屬 area 2，intelligence / AI queue 屬 area 4，maintenance 屬 area 5。
    - ~~Insights「常搜尋」的次數是整個 query family 的歷史總數，不受日期範圍限制~~：已修。新命令 `get_frequent_searches` 只數範圍內的關鍵字搜尋（intelligence migration 9 給 `search_events` 加上訪問時間和索引），14.4M 下 30 天約 10 ms、一年約 145 ms，見 `ipc-performance.md` §8。
    - ~~排程器沒有沙盒~~：已補 `PATHKEEP_PLATFORM_TEST_SANDBOX_DIR`（只在 debug build 生效），dev:demo 與 E2E 都會設。E2E 的 onboarding 仍選 Manual；`schedule.spec`（2026-10-04）在沙盒裡裝自訂間隔、核對檔案、移除。改了 project root 卻沒設沙盒的 debug run 會被排程器拒絕。
    - ~~`export_history` 先把整個結果集載入記憶體；`doctor_report` / `repair_health` 用 `NOT IN`~~：已修。匯出改成逐頁寫入暫存檔再原子改名（1M：heap 1.2 GB → 0.6 MB）；doctor 改成 `NOT EXISTS` 按主鍵查（14.4M：SQLite 暫存 321 MB → 0）。見 `ipc-performance.md` §7、§9。14.4M 全量匯出量過：heap +0.6 MiB、常駐約 92 MiB、4.7 GB 檔。後來改成單一連線（見下一條），66 分鐘的問題已處理。
    - ~~App Lock 面板與已接受文檔不一致~~：用戶 2026-10-04 選 trade-off 選項 B，已做（Touch ID 開關與解鎖、passcode hint、鎖屏「忘記密碼？」；不做 config 路徑列與上次解鎖時間），文檔已改。
    - ~~更改 archive 密碼 / 關閉加密不需要目前的密碼~~：已修（2026-10-04），後端用目前的密碼實際打開 archive 驗證，dev bridge 也繞不過。
    - E2E 偶發失敗（2026-10-04 見過一次，重跑通過）：`history.spec`「a starred page keeps its note after a reload」輸入搜尋後立刻點結果，那一刻列表有兩列同標題（之後只剩一列），strict mode 報錯。疑似舊查詢的結果還在畫面上，屬 History 範圍，未修。
    - ~~合成 Firefox profile 被 Floorp / LibreWolf / Waterfox 各認一次~~：已修，override 只套用在 Firefox。
    - ~~Home「一年的瀏覽」載入中會先顯示「0 次瀏覽」~~：已改，載入中是 skeleton（2026-10-10 確認）。
  - 2026-10-04 用戶：「UI 本身就缺很多東西，prototype 做得很寬泛，很多細節沒做出來，你補上就行。」連結預覽：繼續抓、在 UI 顯示。五條平行補齊**都已合併**：Security（App Lock 方案 B、改密碼要驗證目前密碼）、History（預覽圖、標籤、搜尋語法說明、Rust regex 方言、語意狀態）、Backup（自訂間隔、安裝前顯示檔案、Verify、Browser Direct 匯入、匯入批次復原 / 還原、執行詳情、排程沙盒防呆）、Settings → Background work（佇列、derived state、搜尋排序、診斷）、Insights（day / site / search / page drill-in 與四張規律卡）。合併後全套 E2E 24/24 綠、Rust 全部測試通過（2026-10-04）。另外合併：匯入復原改成只刷新該批網址、2026 RustSec 公告清掉並升 Rust 1.96、Playwright 1.63（每次都留 trace）、匯出串流、常搜尋按範圍統計。
  - 2026-10-04 Backup 補完時記下、還沒修的：
    - ~~`revert_import_batch` / `restore_import_batch` 每次都同步 `rebuild_search_projection` 整個搜尋投影~~：已改成只刷新該批影響的頁（2026-10-10 確認，`takeout/visibility.rs`）。
    - ~~`vite.config.ts` 的 `server.watch.ignored` 含 `**/.claude/**`，在 `.claude/worktrees/` 裡開的 dev server 看不到任何檔案變更~~：已改成只忽略這個 checkout 自己的 `.claude/`（2026-10-10 確認）。
    - 自訂排程間隔上限 30 天是新加的限制（archive.md §2 原文只寫最短 1 分鐘）；`archive.md` 已寫明，要不要放寬等用戶決定。
  - 匯出歷史在 14.4M 要約 66 分鐘（每秒約 3,600 筆），Settings 沒有進度也不能取消。決定（2026-10-04）release 前要修：後端單一連線 + keyset 分頁、目標幾分鐘內；加 `exportId`、`get_export_progress`（輪詢，dev bridge 也能用）、`cancel_export`；前端顯示進度與取消，附 E2E。**已做（2026-10-04）**：後端改完，明文 14.4M JSON Lines 51.5 分鐘 → 40 秒；Settings → Storage 有進度、剩餘時間、停止，`export.spec` 覆蓋。加密 14.4M 也量了：113.8 秒（同 14.4M 筆、4,744 MiB；量時 load average 19，所以偏慢），見 `ipc-performance.md` §9。目標機 4 核預計幾分鐘，有進度和停止。
  - 試跑：`bun run dev:demo`（真後端 + 合成 Chrome×2 / Firefox archive），瀏覽器開 http://127.0.0.1:1420。

- [x] **WORK-INSIGHTS-RESTORE-2026-10** — Insights 回到 v0.3.0 的內容量，預設「全部時間」（用戶 2026-10-08）
  - 起因：用戶在自己的資料上把 Insights 切到 1 年，整個畫面崩潰；並指出舊版 Insights 顯示的資料多得多，而且一打開就是全部時間（有意的設計），新版既不預設全部時間，連選項都沒了。v0.3.0 確實預設 `all`（`src/pages/intelligence/route-state.ts:47`）。redesign 把範圍改成 7d / 30d / 90d / 1y、預設 30 天，並拿掉大半張卡，寫進了 `screens-and-nav.md`，但沒有 trade-off 文檔也沒經用戶同意，違反 AGENTS.md 原則 7。
  - 讀先：`docs/features/intelligence.md`、`docs/features/intelligence-current-state.md`、`docs/design/screens-and-nav.md`（§Insights）、`docs/plan/intelligence-all-time-cache-invalidation.md`、`docs/design/ux-principles.md`、`design-tokens.md`、`ui-review-guardrails.md`、`docs/architecture/ipc-performance.md`。v0.3.0 的畫面用 `git show v0.3.0:src/pages/intelligence/…` 讀；盤點結果見下。
  - 決定：
    - 範圍：全部時間（預設）/ 1 年 / 90 天 / 30 天 / 7 天，加自訂起訖與瀏覽器設定檔篩選（v0.3 都有）。`?range=all` 深連結。
    - 內容：v0.3.0 主畫面與 drill-in 的每一項資料都回來，用新設計語言重畫，不照搬舊版面。保留 v0.4 新增的（活躍時間、常搜尋按範圍統計、Browsers compared、page drill-in 的「為什麼」等）。
    - 全部時間要在 1440 萬條時開得快：後端仍有 v0.3 的 fingerprint 快照（`intelligence_overview_snapshot.rs`，primary / secondary overview 遇到全部時間就讀快照），先在 Modal 上量 14.4M 時每張卡的命令在全部時間下的耗時，再決定全部時間走 overview 快照灌各卡的快取（v0.3 的做法）還是逐卡讀。
  - 步驟：
    - [x] 1. 1 年崩潰（`2025-W41` 被當日期格式化）：圖表改成要日資料、前端按週分組（`insights/buckets.ts`）；卡片渲染失敗只壞那張卡並寫進 log；`insights.spec` 用切換鈕走過每個範圍（含 site drill-in）。
    - [x] 2. 量測：14.4M、全部時間，每個 Insights 命令（含 overview 快照冷 / 熱、匯出後）的耗時與 RSS。2026-10-09 完成，含搜尋的版本見 `ipc-performance.md` §11；慢的列進 13。
      - 2026-10-08 進度（用戶要關機，中斷）：`vault-worker/tests/archive_scale_bench/turso_intelligence.rs` 加了 `insights-30d` / `insights-1y` / `insights-all`（每個 Insights 讀取命令各兩次）與 `export-between-reads`（讀、整包匯出、再讀，看匯出後變慢與常駐記憶體），`turso_reads.rs` 加了 `current_rss_bytes`。**尚未提交、尚未編譯過**。第一次 Modal 執行還在編 release 時被中止，沒有數字。重跑：`offload run --key insights-bench --cpu 4 --memory-gib 8 --timeout-min 300 -- '<touch 前綴>; cargo test --manifest-path src-tauri/Cargo.toml -p vault-worker --release --test archive_scale_bench turso_intelligence::encrypted_intelligence_at_scale -- --ignored --nocapture'`，結果寫進 `ipc-performance.md` 與 ledger，再提交。
      - 注意：全部時間的 overview 快照由重建後的 `warm_overview_snapshots` 寫入，鍵是開始日 `1900-01-01` 加今天的本地日期；真實資料測試用 `2000-01-01` 與 UTC 日期，所以那些 overview 數字是沒走快照的冷算成本。新版 Insights 頁逐卡讀取，不用 overview。
      - 真實資料測試的副本仍在 `/Users/tim/LocalData/pathkeep-realdata-test`（APFS clone 與 release build），留到 Insights 修好後在真實資料上驗證，之後刪掉，並刪 Keychain 項目 `com.yi-ting.pathkeep.realdata-test`，以及本機正式版編譯時 worker 寫進專案的 `src-tauri/target`（2026-10-08 量為 2.5 GB，2026-10-07 第一次真實資料編譯時才建立，全是測試用的產物）。用戶的 PathKeep 可以照常打開（測試用副本與它無關）。
      - 真實資料（386,891 次瀏覽，release build，2026-10-08）每個 Insights 讀取的耗時，全部時間 / 30 天：多數 70–130 ms（每個 section 讀取似乎有約 70 ms 的固定成本，`get_activity_mix_trend` 只要 5 ms）；`get_browsing_rhythm` 0.5 s；`get_habit_patterns` 0.7 / 0.3 s；`get_path_flows` 0.4 / 1.5 s（30 天反而更慢）；`get_compare_sets` 2.5 / 1.9 s（一次回傳全部 3,211 組，沒有分頁）；primary overview 2.5 s（第二次 0.9 s）；secondary overview 5.3 / 3.6 s。量測腳本 `pathkeep-realdata-test/cards.mjs`。
      - 同一份資料上 v0.3 卡片背後的資料品質（要恢復就要先修後端，不能只把卡畫回來）：digest 全部時間 `newDomains` 5,244 大於 `distinctDomains` 4,115；search effectiveness 每個引擎 `avgReformulations` 都是 0，但同一份回應的 hardest topics 有 299 次改寫；stable sources 每列都是 `reference`、從不輸出 entry / landing，且同一網站每個設定檔一列（同一網站出現兩次）；friction 恆為空；compare sets 同一查詢重複多組、無分頁；search concepts 前 15 名有單一字母、單一數字與 "pro"、"open" 之類的詞；activity mix 58% 是 `unknown` 類別；observed interactions 只有 foreground 時間有值（一個登入確認頁顯示 65 分鐘），捲動 / 打字恆為空；common paths 前幾名都是「搜尋引擎 → 某網站 → 搜尋引擎」來回。
    - [x] 3. 範圍：全部時間（預設）、自訂、設定檔篩選；全部時間的長條按月（跨度超過約 18 個月時），每條的 key 仍是起始日期。
    - [x] 4a. 主畫面先補回資料可信的卡（2026-10-08 已做：KPI 加新網站 / 深入瀏覽 / 重新打開的頁面；熱門網站前 40、三種排序、卡內捲動；節奏下方的平日 / 週末每天平均與最忙時段；新網站走勢；在哪裡搜尋；搜尋什麼；頁面按「多少與去哪 / 什麼時候 / 搜尋 / 規律」分段；進頁讀兩批。2026-10-09 已做：Discovery rate〔新網站卡寫出占範圍內網站的比例〕、多瀏覽器的共同網站〔後端改按各設定檔合計的瀏覽排序，卡上寫出最常去的三個〕與各設定檔主要去哪兩類網站。不補：Spotlight、Observed Interactions〔`screens-and-nav.md` 寫明〕；Common Paths 已以「在網站之間怎麼走」補回）（見下方 4 的清單）：Period Summary 的 Deep Reads / Refinds / New Sites（New Sites 已修）、Spotlight、工作日 vs 週末與尖峰時段、Browsing Rhythm 日曆、Top sites 完整清單、搜尋引擎排名、search concepts（已濾掉單一字母與數字）、query families、Interrupted Habits、Discovery Trend、Multi-Browser 的共同網站與類別、Common Paths、Observed Interactions（附說明：只有前景時間）；進頁時先批次讀 primary overview 灌各卡快取，再讀 secondary（accepted 契約：不得一次 fan-out 二十多條讀取）。
    - [x] 4b. 後端資料修正，修好才把卡補回。2026-10-08 已做：搜尋改寫延長 trail；compare sets 建置時算好、分頁；habits 從日 rollup 取最後造訪；節奏從日 rollup 的每小時計數加總；KPI 列與 top sites / breadth / habits / 各瀏覽器 / common paths / 網站頁改成在 rows 表上依範圍索引 seek，不再經 generation view 整代讀（`intelligence_read_plans` 擋回歸）。14.4M、30 天修前：digest 126 s、top sites 55 s、rhythm 34 s、breadth 60 s、habits 140 s、browsers 149 s、paths 72 s、網站頁 55 s，primary overview 588 s、secondary 351 s。修後（同一環境，`ipc-performance.md` §11）：30 天 primary 3.3 s、secondary 4.3 s；一年 37.8 / 55.0 s（top sites 16 s、habits 18 s、breadth 15 s、各瀏覽器 32 s、common paths 9 s、digest 3 s）；全部時間走快照每批 1.5 s，但快照裡沒有的讀取（改 top sites 排序、下一頁）要 74 s。重建 5,721 → 5,955 s：日 rollup 241 → 1,293 s（新索引，網站索引按網站順序寫入），快照暖機 1,964 → 844 s。bench 的資料幾乎每次瀏覽都是新的網站-日列（每天約 8,600 列），是這些讀取的最壞情況。還沒做：長範圍——top sites / breadth / habits / 各瀏覽器各讀一次同一批網站-日列，改成一次讀完共用；有界範圍的 common paths 仍重放範圍內每次瀏覽；先在真實資料上量每天的網站-日列數，再決定要不要月 rollup（2026-10-10 量了，見 14：真實資料每約 18 次造訪一列，不做月 rollup）；bench 改成 Zipf 分佈另列一步，前後各量一次。加 1 萬筆（14.4M 上）要 57 分鐘、峰值 3.1 GB：aggregate 每次重走全部瀏覽兩遍（43 分鐘），再重暖全部時間快照（14 分鐘，其中全部時間 habits 單獨 1.85 GB）。**違反已定案文檔，要修回**（2026-10-08 已修）：`intelligence.md`「cold path 仍以 secondary overview batch 為主，不能退回多個 foreground IPC fan-out」，但現在非全部時間的範圍不讀 secondary batch、各卡自己讀（`overview.ts`）。做法：把 secondary 變便宜（common paths 有界範圍改讀按日存好的路線；breadth / 各瀏覽器與 top sites / habits 共用一次網站-日讀取），再讓每個範圍都讀兩批。2026-10-10 收：還沒做的都做了（共用讀取 ③、`session_paths` ①、真實資料的網站-日列數、Zipf 形狀即 ⑤ (a) 的 `habits`），月 rollup 依 ⑤ (d) 不做。
      - **現況（2026-10-10）**：①②③④⑥ 都已做並過 gate（分類改動在 14.4M 量過，`ipc-performance.md` §11）。⑤：(a) 已量；(c) 已做——到今天為止的 1 年 / 90 / 30 / 7 天（所有設定檔）跟全部時間一樣存快照，每次建置後暖好、app 在新的一天打開時背景補暖，範圍切換在任何形狀上都馬上有數字（14.4M 最壞形狀，一年第一批 5.7 ms）；(b) 量過、不做：最壞形狀一年在 SQL 裡按網站分組 18.7 s，共用讀取 19.9 s，時間花在走過那些列，不在帶進 Rust；(d) 自訂一年在最壞形狀上第一批 39.9 s（KPI 列讀這一年與前一年的網站-日列，各約 20 s；再讀 1.6 s），habits 形狀 1.74 s，真實資料 67 ms。網站-月 rollup 的 trade-off 已寫（`docs/architecture/research/2026-10-site-month-rollup.md`，附真實資料的密度），用戶 2026-10-10 選 A：不做。只有每天幾千個不同網站的 archive 會慢，而且只有第一次（之後 1.6 s，卡片先出骨架、畫面不卡）；自訂範圍的目標不再涵蓋最壞形狀。真實 archive 若有自訂一年第一批超過 3.3 s，再做 B。
      - 順序（2026-10-08 用戶要求把備份後重算排進來）：① common paths 有界範圍改讀 `session_paths`（已做）；② 每個範圍都讀兩批（已做）；③ 網站-日共用一次讀取（已做；順帶修了全部時間快照的指紋每次掃整個 visits 表）；14.4M bench（最壞形狀）：全部時間第一批 1.5 → 0.11 s，一年第二批 55 → 0.9 s，快照暖機 14 → 3.5 分鐘；**一年第一批仍 39 s**（共用讀取一次走完一年 315 萬列網站-日，逐列帶進 Rust 比原本 SQL 分組每列更慢；真實資料 74 ms：bench 每次瀏覽一列網站-日，真實資料約 19 次瀏覽一列，bench 密了約 19 倍）。**⑤ 要修，合併前做**（用戶 2026-10-08 確認）：目標是 14.4M 上一年第一批不比 30 天那批（3.3 s）慢，最壞形狀與 Zipf 形狀都量。依序：(a) bench 加 Zipf 形狀，量真實密度下的一年第一批（2026-10-08 已量，`PATHKEEP_BENCH_SHAPE=habits`，14.4M、4 核 8 GB：一年第一批 1.74 s〔再讀 0.24 s〕、第二批 1.28 s〔其中 common paths 0.92 s〕；全部時間兩批走快照 15 ms，common paths 1.35 s；加 1 萬筆 13.7 分鐘〔refind pages 一個階段 12 分鐘，④ 處理〕；整包匯出 5 GB 9.6 分鐘，匯出後常駐記憶體停在 870 MB 不回落，要查。Zipf 形狀已達標，最壞形狀仍 39 s，所以 (b) 照做）；(b) 共用讀取在 SQL 裡先按網站（與設定檔）合併、只帶需要的欄位，不再逐列帶進 Rust；(c) 每次建置後在背景暖 30 天 / 90 天 / 一年，像全部時間的快照一樣，預設範圍一打開就有；(d) 做完 (b)(c) 自訂範圍仍超過目標，就提網站-月 rollup（改 data model，先寫 trade-off 文檔給用戶）。真實資料（2026-10-08 第二次）：重建 145 → 40 s，一年兩批 348 ms / 2.0 s → 67 / 43 ms，全部時間兩批 4 / 3 ms，一年 common paths 1.45 s → 22 ms，只剩全部時間的 common paths（所有設定檔）151 ms（`ipc-performance.md` §11）；④（用戶 2026-10-09 選 B，提案見 `docs/architecture/research/2026-10-incremental-aggregates.md`）aggregate 只算變動的日子：refind pages / habits / common paths / compare sets / query families 改成增量，不再每次備份重走全部瀏覽兩遍（14.4M 上加 1 萬筆 43 分鐘）。每步做完在 14.4M bench 上量加 1 萬筆的時間與峰值記憶體。2026-10-09 已寫：全部時間的路線改由 `session_paths` 計數（跟日期範圍同一套數法，`session_paths.rs` 對手算驗全部時間）；習慣不再存表，停掉的習慣與習慣的說明讀取時由日 rollup 算（與習慣卡同一個分類規則，「停掉了」跟著今天變，存下來會過期）；加 10 萬筆以內的備份原地更新 aggregate（`build_append.rs`：反覆打開的頁面按頁、路線按「寫過的日子之後減之前」、compare sets 從上次開著的 trail 起重走、query family 從存好的 family 接著加，開著的 trail 的搜尋改了種類就整組重算、只寫不同的；全部算好、一個交易寫入），更大的或存表不合預期就照舊建新一代。`append_aggregates.rs` 驗三次追加（切在 session、trail、compare set 中間）與一次完整建置逐列相同。14.4M bench（realistic 形狀，2026-10-09）：加 1 萬筆 376 s（之前 13.7 分鐘）——facts / rollup / session 7 s、refind pages 270 s（5,378 頁各自從全部造訪重讀，最常去的幾頁佔了大半）、compare sets 6 s、路線 / families / 寫入不到 1 s、全部時間快照重暖 85 s；完整建置 2,385 s，峰值 474 MB（`ipc-performance.md` §11）。**接著做**：refind 改成把新造訪併進存好的那列（天數、trail、搜尋到達、手打回訪、最近造訪樣本都能接著算；本來不夠格、沒有列的頁才整頁重讀），快照改成只暖變動的部分。⑥ 2026-10-09 已寫、待 gate：規則版本分成 URL 規則（正規化、網站、搜尋；變了就重建）與分類規則（matcher、各 pack、用戶給網站的分類；`category_version`）；只有分類變了就原地重新分類（`build_reclassify.rs`：每個 URL 分類一次，只改分類真的變了的造訪，記下它們的日子與 trail；日 rollup 只重做那些日子、先刪該日的類別列；compare sets 只重走那些 trail，與 append 同一個交易寫入）。`tests/reclassify.rs` 驗只改分類、以及改分類同時追加，各與從頭建置逐列相同（facts、四張日 rollup、aggregates）。還要在 14.4M bench 上量一次分類改動。stable sources 重新定義、friction、activity mix 的 unknown、common paths 的來回、全部時間快照的設定檔按需暖機；以及把 search effectiveness、compare sets、common paths、改寫搜尋、stable sources 的卡補回。
      - 搜尋 trail 每次搜尋都另起一條（`intelligence_structural_stream.rs` `process_visit` 遇到搜尋就 `finish_trail`），所以每條 trail 只有一個查詢、`reformulation_count` 恆為 0；同一 session、`TRAIL_GAP_MS` 內、同一引擎且查詢相近（query family 的相似度）的再搜尋應延長 trail、算作改寫，landing 取最後一次搜尋後打開的頁。影響 search effectiveness、stable sources、compare sets、search drill-in 與 structural 測試。
      - Stable sources：`build_stages.rs` 的 role 是「refind 頁數 ≥ landing 次數就 reference」，從不產生 entry，每個設定檔一列；改成「搜尋落在哪些網站」：跨設定檔合併，按落地的搜尋數排序，附該站反覆打開的頁數。
      - Compare sets：每次讀取都從範圍內所有 trail members 現算（真實資料 2.5 s，14.4M 全部時間會讀數百萬列），無分頁、同一查詢重複；改成建置時算好存表，按查詢合併、分頁。
      - Friction 恆為空；activity mix 58% `unknown`（taxonomy 覆蓋。2026-10-08 真實資料：58.5% 的造訪是 unknown，但前 100 個網站只有 18 個顯示 unknown——網站一天的分類取名稱最小的，少數被歸類的頁面替整站貼了標籤，GitHub、YouTube 這類只有部分路徑有規則的網站，其餘頁面都是 unknown；exact rule 只比 registrable domain，Google 文件、郵件、Gemini 都算搜尋。已改：主機優先比對、各區 pack 約 900 條站點規則、路徑規則網站加整站規則、網站分類取多數；頁面標題的詞只定頁面種類、不再替網站貼類別（「tokio vs smol」的部落格被歸成購物）。真實資料重量：unknown 58.5% → 26.1%；新版打開副本時因規則變了自動重建（65 s）。Activity Mix 以「哪類網站」補回，未分類排最後；讓用戶改網站分類的入口另列 `WORK-SITE-CATEGORY-REVIEW`（BACKLOG）。**⑥ 要修，合併前做**（2026-10-08 提出）：規則版本現在含每個 pack 的版本，清單一改就整個重建（14.4M 約 97 分鐘），之後用戶改一個網站的分類也一樣。分類只影響每次造訪存的分類、每日網站 / 類別 rollup、compare sets（頁面種類）與快照，session、trail、路線、習慣、重開頁面、query family 都不看分類。做法：分類規則（matcher、pack、用戶 override）的版本與其他建置規則分開；只有分類規則變了就走「重新分類」：每個不同的頁面分類一次（14.4M 時 288 萬頁，不是 1440 萬次造訪），只改分類真的變了的造訪，只重建那些造訪所在日子的 rollup 與所在 trail 的 compare sets，再暖快照；成本跟著改動的多少走，不跟著 archive 大小。在 14.4M bench 上量一次清單改動的時間與峰值記憶體；`WORK-SITE-CATEGORY-REVIEW` 以此為前提）；common paths 被「搜尋引擎 → 某站 → 搜尋引擎」來回佔滿；`get_path_flows` 30 天比全部時間慢（1.5 s 對 0.4 s，全部時間走預算表）；`get_habit_patterns` 0.7 s、`get_browsing_rhythm` 0.5 s。
    - [x] 4. 主畫面補回（2026-10-10 對過清單：每一項都有卡，或在 `screens-and-nav.md` 寫明不補——Spotlight、年度回顧頁〔Home 的年度熱力圖可翻年、點日〕、Observed Interactions；Interrupted Habits 是「習慣」卡的「已中斷」；Friction & Dead Ends 是「試了好幾次的搜尋」）：Period Summary 的 New Sites / Deep Reads / Refinds；Spotlight；工作日 vs 週末、尖峰時段；Browsing Rhythm 日曆（年分頁、點日展開）；Top sites 完整清單（20、排序、篩選）；Stable Answer Sources；Search Activity（引擎、概念、查詢瀏覽、query families）；Activity Mix；Search Effectiveness；Friction & Dead Ends；Interrupted Habits；Discovery Trend（每週新站率）；Common Paths；Compare Sets；Multi-Browser 的共同網站與類別；Observed Interactions；refind 的因子與 explain。
    - [x] 5. Drill-in 補回：day（Activity Mix、Query Evolution、Refinds）；site（trails KPI、到達方式、來源 referrers、compare / path 焦點——後端 `DomainDeepDive` 拿掉了 `arrival_breakdown` / `top_referrers`，要補回）；session、trail、query family、compare set、year review 頁。2026-10-09 已做：day 補新網站 / 深入瀏覽 / 重新打開的頁面 KPI、哪類網站（與前一天比）、比較過的頁面、搜尋寫出一共搜過幾次、時段裡開出 trail 的搜尋寫出之後幾頁與改寫幾次；search 的 trail 寫改寫次數；page 的分數；比較過的頁面列出整組、次數、第一個打開的、日期連到那天；site 補網站類別、「怎麼來到這裡」與「接著去了哪裡」（新表 `site_flows`，看瀏覽器記的 opener；v0.3 的三類會重疊，來源 / 去向從沒有資料，見 `deterministic-intelligence.md` §5.7）。順帶修了 `from_visit` 的 0：Chromium / Firefox 用 0 表示沒有 opener，建置卻當成有，手打回訪從沒算到、每次造訪都算一步連結。session / trail 不另開頁（資料在 day 與 search 頁內展開），year review 不補（自訂範圍選一整年；`screens-and-nav.md` 寫明）。「之後打開幾頁」與「每次搜尋打開幾頁」用 trail 存的頁數（`max_depth`：落地頁與之後打開的頁，不算改寫的搜尋；之前用造訪數減一或最後一頁的序號，改寫的搜尋也被算成頁）。v0.3 site 頁的「在這個網站上搜尋什麼」也補回：網站的搜尋引擎（規則的主機在這個網站上）在範圍內的關鍵字搜尋，跟「常搜尋」同一種數法，經新索引 `idx_search_events_engine_time` 只讀那個引擎的範圍（v0.3 掃這個網站的每次造訪）。v0.3 各 drill-in 的 explain 面板（`explain_entity`）不以面板補回：它給的是規則一句話加上「分數」因子，trail / family / compare set 的權重是隨手定的，不是使用者看得懂的證據；規則改由各卡的 ⓘ 說明（時段的 30 分鐘、trail 的吸附條件、比較過的頁面的定義），真正有用的那一點——這個時段算不算深入瀏覽——改成 day 頁時段列上的標記，連回上方的 KPI；頁面的分數仍在 page 頁的「為什麼列在這裡」逐項列出。
    - [x] 6. E2E：每張卡的數字對照 fixture 手算（2026-10-10 對過：主畫面每張卡在 `insights.spec` 對 fixture 算過，各範圍與自訂範圍、設定檔篩選都走過；day / site / search / page 四種 drill-in 在 `insights-drill.spec`，另加兩個 github.io 網站各算一個）（中等以上難度場景），每個範圍、每個 drill-in 都走過。2026-10-09：節奏的最忙時段（30 天，按小時手算前三）；比較過的頁面——fixture 種一個在兩家店（amazon.com / amazon.de）來回看同一商品的搜尋，放在沒有別的瀏覽的一天，`insights-drill.spec` 在那天的頁面驗它是唯一一組、兩頁的次數與先打開的那頁，再走進頁面與搜尋。不手算 fixture 隨機產生的比較組：那要照抄 URL 分類規則。
    - [x] 8. Home（用戶 2026-10-08 回報）：app 剛打開時 dashboard 的數字是空的，還沒算出來時要有載入動畫（skeleton），不是空著。原因有兩個：卡片把「建置中、還沒有資料」當成「沒有資料」；新的 Insights store 沒有東西排第一次建置。現在卡片保留 skeleton，並寫一行「正在第一次整理你的洞察…」或「正在更新你的洞察…」，算完自己填上；打開 archive 時，若有瀏覽紀錄卻從沒建過（或被清除），或是用別版規則建的，就排一次重建（`insights_build_needed`）。`first-run.spec` 在背景工作暫停時打開 Home 驗證。
    - [x] 9. **換時區後的日子（用戶 2026-10-09 決定 B）**。洞察按建置當下電腦的時區把每次瀏覽歸到某一天（`local_date_key`，夏令時間按每個時刻各自算，沒問題）；建置規則不含時區，換了時區只接著算新資料，新的按新時區、舊的按舊時區，結果跟從頭重建不同。④ B 讓整個重建更少發生，混用會留更久。選項：(A) 電腦時區一變（看 IANA 名稱，不看 offset）就整個重建：日子永遠是現在的時區，但出差一週就重建兩次（14.4M 約 97 分鐘），舊日子也會跟著搬到旅行地的時區；(B) 洞察固定一個時區（第一次建置時的時區，Settings 裡顯示、可改，改了才重建）：出差不動日子、結果穩定，但洞察裡顯示的時刻也要用這個時區，跟 History 用的電腦時區可能不同，要標出來；需要時區資料庫（`jiff` 或 `chrono-tz`）。建議 B。 **用戶決定（2026-10-09）**：走 B，電腦時區跟洞察的時區不同時要提示；另外存下來的資料要盡可能不依賴時區——用戶出差沒改時區、這時自動備份觸發，資料也不能壞，照最佳做法。要做：(a) 盤點 archive 與 Insights 存了哪些依賴時區的值（本地日期、本地時刻、沒帶 offset 的時間字串、排程時刻），原始資料只存 UTC 時刻（加原始時區 / offset 當證據），本地日期只出現在可重建的衍生資料裡；(b) 洞察時區（IANA 名稱）存在設定裡，第一次建置時取電腦的，Settings 顯示、可改，改了重建；(c) 電腦時區跟它不同時提示一次並可一鍵改；(d) 時區資料庫用 `jiff`（BurntSushi，含 tzdb）或 `chrono-tz`，依供應鏈規則評估；(e) E2E 在不同 `TZ` 下備份與讀洞察。
      - 2026-10-09 盤點（唯讀）：archive 存的時刻全是 UTC（各 parser 都換成 Unix ms，`*_at` 用 `now_rfc3339` 的 UTC），沒有本地日期欄位；每次備份還記了當時的 IANA 時區（`runs.timezone`），但沒人讀。設定與排程只存時長，到期判斷 UTC 比 UTC，macOS `StartInterval` 不看時區。**會壞的是洞察**：`date_key`（四種日 rollup、`intelligence_day_counts`、`session_paths`、`site_flows_rows`）、日 rollup 的 24 個小時格、`cross_day_count` / `distinct_days`、建置狀態裡存的本地日字串（`dirty_dates`、`paths_from_day`、進行中路線的 `date_key`）都用 `chrono::Local` 算，增量建置原地寫（INSERT OR REPLACE、不刪那天舊的列）；系統時區一變（macOS 可依位置自動改），台北 → 洛杉磯時邊界那天的造訪會從再次造訪過的網站消失，反方向會重算兩次；中斷的建置換時區續跑也一樣；建置規則與狀態裡都沒有時區，沒有任何東西會觸發重建。另外：搜尋的 `after:` / `before:` 用 UTC 日，其他日期篩選都用本地日；Ask agent 格式化時間用開聊天當下的固定 offset，跨夏令時間的造訪會差一小時。照 B 做：洞察時區存進設定、寫進建置規則（換了就整個重建），洞察的所有日期 / 小時都用它算，不再用 `chrono::Local`；`after:` / `before:` 跟 History 一樣用電腦時區；agent 改逐筆換算。
      - 2026-10-09 實作（做法與證明見 `insights-time-zone.md` §3）：`InsightsZone`（`chrono-tz`）；建置時區＝Settings 選的，否則已發佈資料的（`intelligence_generations.time_zone`），否則電腦的；時區在 `rule_version` 與建置狀態裡，追加只用狀態裡的時區；讀取按已發佈的時區解讀日期。Settings → General「洞察的時區」（可搜尋），改了就排重建（上一次失敗也排；建置中改的，背景佇列跑完再排）；`get_insights_time_zone` 讓前端在重建時每 5 秒看一次，完成後重讀所有洞察。視窗的時區跟洞察不同時，Insights 與 Settings 提示，可改用或保持（記下當時的電腦時區）。洞察與 Home 的洞察卡：今天、範圍、日子按洞察時區，時刻在兩者不同時帶時區；日子用 `format.day`。`after:` / `before:` 按電腦時區；Ask 用電腦的 IANA 時區逐筆換算。順帶：只有測試在跑的 structural stage 刪掉。測試：`zone_change.rs`、`insights_zone.rs`、E2E `insights-time-zone.spec.ts`。
    - [x] 10. 中文、日文搜尋斷詞（2026-10-09 提出）：洞察拆搜尋只看空格，沒有空格的中文整句算一個詞，換個說法就分不到同一組、「搜尋最多的詞」列出整句。2026-10-09 已寫、待 gate：ICU4X `icu_segmenter`（Unicode Consortium，與 `icu_normalizer` 同一套；review 見 `deterministic-intelligence.md` §7、大小見 `tech-stack.md`）；顯示與計數用字典切出的詞，比較兩次搜尋用去掉虛詞後的相鄰兩字（字典會按前後文把同一句切成不同的詞）；加中文（繁簡）與日文虛詞；`structural-rebuild-v8`。fixture 加兩個沒有空格的中文搜尋，`insights-drill.spec` 驗它們是同一組搜尋，`insights.spec` 驗「搜尋最多的詞」每個詞的次數。之後在真實資料上看分組。
    - [x] 11. ④ 的追加在 14.4M 上變慢（2026-10-09 bench）：refind 合併每頁 2.4 s（5,378 頁要 3.6 小時，舊做法 270 s）。原因是查存好的那一列被 Turso 規劃成走 `idx_refind_pages_profile_score (profile_id=?)`，每頁讀一遍整個設定檔的 refind 列；改成 `INDEXED BY idx_refind_pages_canonical`。順帶：compare sets 用 `trail_id IN (...)` 查 trail 被規劃成讀整代，改成跟 `VALUES` join（完整建置也走這裡）。`append_plans.rs` 擋回歸：追加的整個建置裡，大表的每個讀、刪、改都要用到自己的鍵（`vault_store` 現在也記 DELETE / UPDATE 的計畫）。2026-10-09 量（用戶要的三件事，`ipc-performance.md` §11）：追加 1 萬筆 126 s，其中 94 s 是寫 path flows——寫之前先查這條 flow 在不在，被 Turso 規劃成走 `idx_path_flows_profile_rank (profile_id, step_count)`，每條讀一遍同長度的所有 flow（4,812 條、每條 19 ms）；改成一次 upsert 並 `RETURNING` 次數判斷是不是新的。`append_plans.rs` 原本沒抓到（它把 step_count 當成鍵），現在 step_count、kind、query_kind、search_engine、page_category 也算「不能定位到一列」的欄位，在舊碼上跑確認會失敗、且只抓到這一條。改分類 62–72 s：61 s 是把 288 萬頁全部重新分類一遍，一個網站的覆寫也一樣（可以只重分那個網站的頁，未排）。完整重建沒有變慢：同一台機器上改動前 2,777 s、改動後 2,823 s，之前的 2,850 對 2,385 s 是兩台不同的機器。**但 bench 一筆搜尋都沒有**（每頁都是 `site{n}.test/page/{id}`），搜尋、trail、query family、中文斷詞在 14.4M 上從沒量過；`habits` 形狀現在 4% 的瀏覽是搜尋（真實資料的比例，`search_history::synthetic_searches`：重搜、改寫、Zipf 詞頻、中文），重跑中。
    - [x] 12. 兩則提醒（2026-10-09），已寫、待 gate（`structural-rebuild-v10`）：(a) query family 只拿新搜尋跟這組的第一次搜尋比，第一次剛好是較長的說法時（「台北天氣預報」先出現），之後的「台北天氣 v2 eg」就另成一組，同一件事在首頁出現兩次。已定案的 `deterministic-intelligence.md` §5.5 要改寫保留在同一組，所以照規格改。第一版（v9）跟組裡任何一種說法比：合成的 57.6 萬次搜尋上一組串進 30.5 萬種說法裡的 16.5 萬種、建置 46 分鐘且越來越慢（`intelligence/tests/family_scale.rs`）。v10：同一種說法進已有它的那組；跟前一次搜尋在同一條 trail 裡就進那次的組；否則只跟每組第一次搜尋比，共用一半而且至少兩個詞才算像、取最像的（一樣像取最早的），索引按詞與大小、只讀還可能勝出的大小與最少的詞；「一方全在另一方裡也算」拿掉了，它讓很短的第一次搜尋變成收進成千上萬種說法的大組。放棄：倒過來、隔天才搜的改寫鏈會分開（§5.4 寫明）。E2E 不再只照抄規則：`home.spec` 另驗 fixture 想表達的結果（每個搜尋與它的改寫、兩個中文說法，在每個設定檔裡都是一組）；這個測試第一次跑就抓到「只取第一個夠像的組」會把「fujifilm x-t5 vs a7c ii v2 eg」分進「a7c ii autofocus」那組，所以改成取最像的。(b) 網站頁「怎麼來到這裡」：Safari 與 Takeout 不記錄從哪一頁打開，只有它們的造訪時卡片原本說「沒有從別處來的瀏覽」，其實是不知道；`site_flows` 另記「沒記錄」，卡片改說無法知道，兩種都有時寫出幾次沒算進來；`takeout-import.spec` 驗匯入後的網站頁。
    - [x] 13. 有搜尋之後的 14.4M 讀取（2026-10-09 bench，`ipc-performance.md` §11）：「搜尋什麼」（`get_top_search_concepts`）30 天 2.5 s、全部時間 4.0 s；search trails、friction、query families 不管範圍多大都要 0.1–1 s，表示讀的比範圍多；30 天第一批因此從 0.19 s 變 2.8 s，一年 1.4 → 4.3 s。逐一看計畫與做法，目標回到沒有搜尋時的水準。順帶：common paths 一年 0.9 s、全部時間 1.8 s；第一次讀 interrupted habits 2.8 s；追加之後暖全部時間快照 28 s（沒有搜尋時 7 s）；改一個網站的分類會重分全部 319 萬頁（67 s），可以只重分那個網站的頁。 2026-10-09 完成：搜尋什麼、query family 與 trail 的總數、friction、最難的主題都只讀範圍內的列（friction 用部分索引；trail 按開始時間算），`intelligence_read_plans.rs` 跑每個洞察讀取擋回歸；30 天第一批回到 0.29 s（Xeon），一年 1.7 s，細節 §11。剩下的列進 14。
    - [x] 14. （2026-10-10 整理：預設範圍走快照〔⑤ (c)〕，第一次讀 interrupted habits 的 0.84 s 也在 primary overview 裡、一起進快照；改一個網站的分類只重分那個網站的頁，要等能改分類的介面〔`WORK-SITE-CATEGORY-REVIEW`〕，搬去那裡做；剩下長的自訂範圍，用戶 2026-10-10 選 ⑤ (d) A，不另做。）長範圍的讀取（2026-10-09，14.4M 有搜尋、一年、Xeon）：common paths 1.1 s（沒有搜尋時就 0.9 s）、搜尋什麼與最難的主題約 0.5 s、stable sources 與常搜尋約 0.2 s，都跟範圍內的列數成正比；第一次讀 interrupted habits 0.84 s（之後 1 ms，查為什麼第一次這麼久）；追加之後暖全部時間快照 28 s（14.4M，有搜尋）；改一個網站的分類會重分全部 319 萬頁（約 67 s），可以只重分那個網站的頁。長範圍要再快就要按月或按日先存好（搜尋詞、路線），先量真實資料上的列數再定。2026-10-10 在用戶真實資料的副本上量（本機、只數，374,889 次造訪、527 天）：網站-日列每天平均 39（p50 37、p90 68、p99 99、最多 119），共 20,629 列，約每 18 次造訪一列；網站流向每天平均 54（p99 204）；搜尋 15,959 次，每天約 30。bench 每天約 8,600 列、幾乎每次造訪一列，按每次造訪算比真實資料多約 18 倍；照真實的比例，14.4M 次造訪約 79 萬網站-日列。所以不做月 rollup：長範圍讀的列數跟真實的網站-日列成正比，先把 bench 改成接近真實的分佈（Zipf，每天幾十到一百多個網站）再量，量到慢的再針對那一項。量了（⑤ (a) 的 `habits` 形狀，每天約 450 列，仍比真實資料密）：自訂一年第一批 1.74 s，達標。
    - [x] 7. 文檔：`screens-and-nav.md` §Insights、`intelligence.md`（舊「首次進入預設 Month」的說法本來就與 v0.3.0 不符，一併改正）、CHANGELOG。2026-10-09：`intelligence.md` 的介面對照列出現在的卡與兩批讀取，範圍一段改寫（舊 Day / Week / Month / Quarter / Year 已不存在），設定檔篩選那條標為已做；CHANGELOG 已寫（2026-10-10）。

- [x] **WORK-TEST-AUDIT-2026-10** — 舊 unit test 審查（用戶 2026-10-08）
  - 起因：早期讓 AI 寫大量 unit test、追求 100% mutation，東西仍一碰就炸；用戶擔心這些測試在 pin 錯誤或細微的行為，之後每次改動都得背著。專案已改成 E2E 為主（AGENTS.md「測試是契約」）。
  - 做法：按區域審查，每個測試分成：pin 錯誤行為（附文檔依據）／pin 實作細節／mutation 遺留／該留。報告與計畫在 `docs/plan/test-audit-2026-10/`（約 2,400 個測試：A 22、B 235、C 825、D 1,338）。動手前逐條核對。
  - [x] 1. 審查報告（2026-10-08）。
  - [x] 2. 安全（P0，2026-10-08）：Ask 的連結改走 `open_visited_page`，`file://` 只在 archive 裡有造訪時才打開，`open_external_url` 不再接受 `file://`（`links.spec`）；og:image 與 content fetch 的每一跳轉址都檢查私有位址，content fetch 不再有 `cfg(test)` 的放行版本；Bilibili 回應邊讀邊限 64 KiB；31 個只需本機 mock server 的網路測試恢復執行。測試 embedding 連線送空的 `Bearer` 只送到用戶自己設定的端點、不帶秘密，移到 3。
  - [x] 3. 產品錯誤（P1，見 README。已修：Threads 把寫法數當天數。2026-10-08 已寫、待 gate：AI 重建索引的時間估計拿掉〔用已移除的 candle 速度，10 萬頁說 22 小時〕，只說要索引幾頁；agent 的日期篩選改用本地日；洞察「部分可用」的原因改用代碼翻成使用者語言；Windows 排程被拒時顯示翻譯後的文字而不是 i18n key；中斷的對話標題不再是英文「Untitled conversation」；清除索引佇列不再把失敗的工作改成已取消；查詢的 embedding 不再對沒有金鑰的端點送空的 `Bearer`〔不只連線測試，每次語意搜尋都會送〕。另寫、待 gate：備份後的警告〔備份之後的工作（Insights、語意索引、連結預覽、內容抓取）產生的警告寫回同一筆 run；執行紀錄依 code 用使用者的語言寫成一句話，附修法；搜尋詞、連結預覽這類順利完成的附帶工作改放摘要下方，不算警告；手動備份有警告時，完成通知寫幾則並可直接打開那筆 run（`?run=`）；`backup.spec` 驗從首頁備份、繁中顯示〕；`.jsonl` 不再被當成 Takeout 匯入〔parser 拿掉 JSON Lines 分支與 `titleUrl` / `pageTitle` / `visitedAt` 這些不是 Takeout 的欄位；測試的 fixture 改成真的 `Chrome/BrowserHistory.json`；新的 `takeout-import.spec` 驗資料夾裡的 `.jsonl` 不匯入、再匯一次不重複〕；History 語意搜尋的日期與瀏覽器篩選交給後端〔後端本來就對每筆造訪先套篩選再排名，只是 History 沒傳；`AiSearchRequest` 加 `browser_kind`，前端不再在每頁 50 筆上自己過濾，篩選時也顯示筆數。E2E 要等 6 的假 embedding server〕；較小的：HTML 匯出宣告 UTF-8；entity reference 欄位用 camelCase；重開的對話保留每個引用的 profile（`agent_citations.profile_id`）；連線測試的工具支援跟 agent 實際送工具的判斷用同一條規則；`run_code` 沒有 return 時告訴模型「沒有回傳值」而不是 `null`；YouTube 網址的 query 裡有沒有 `=` 的參數也找得到影片 id；英文 lexicon 詞要整個詞相符（`m5-taxonomy-v3`）；清除洞察的預覽算進所有會刪的表；compare sets 改看同一層的兄弟頁（`structural-rebuild-v3`）；主機回 429 時照它的 `Retry-After` 整台停送，不再一秒後重試。索引檔最後一筆寫到一半時，下次增量建置先切掉那半筆（之前每次都失敗到全部重建）；sidecar 檔頭壞掉時語意搜尋退回 `.pkmap`，不再整個失敗（兩者的 E2E 隨 6「建置中斷再續」）。舊版 app 留下、讀不懂的 rekey / import 標記：只有在 archive 與 source evidence 的加密狀態一致時才刪，不一致就留著、開啟時走復原畫面（quality-matrix 鐵律 3；之前一律刪掉並「修好」成混合狀態）。Chrome 系瀏覽器的停留時間（2026-10-09 已寫、待 gate；用戶 10-08 同意）：微秒原樣存進 `_ms`、讀出來大 1000 倍，從 archive 格式建立那天就是這樣；parser 寫入時換成毫秒，舊資料在升級那一次轉換時除以 1000（Turso 格式未發佈，不必原地遷移）。Firefox、Safari、Takeout 沒有停留時間，不受影響。`export.spec` 驗新備份，`upgrade.spec` 驗 v0.3.0 的資料；trade-off 見 `docs/architecture/visit-duration-unit-tradeoff.md`。Firefox 的 visit type 被當成 Chrome transition 只影響沒有呼叫者的 `get_browse_day_insights`，隨 4 一起刪）：AI 重建估時用已移除引擎的速度（10 萬頁說 22 小時）；agent 日期篩選用 UTC 日；英文或 i18n key 直接上畫面；Threads 把搜尋的不同寫法數當成天數；Chrome 停留時間微秒當毫秒；Firefox visit type 當 Chrome transition；`.jsonl` 被當 Takeout 匯入；History 語意搜尋在前端篩日期；備份後的警告沒人看到；以及 README 列的其餘項目。每項用 E2E 證明，連同 pin 它的測試一起改。
  - [x] 4. 刪 B / C，連同只有它們在用的程式碼（`cfg(coverage)` 雙胞胎、production 裡的測試替身、沒有呼叫者的命令）；只在畫面上到不了、但已定案文檔說已上線的 candle embedding：用戶 2026-10-09 決定拿掉（2026-10-15 用戶更正：當時說的是檢查死代碼，沒有明確批准刪除，有價值應補 UI；見 `WORK-AI-EMBED-INAPP`）（連同只測它的測試、退回外部服務的分支、文檔裡「已交付」的說法）。2026-10-09 已寫、待 gate：審查階段的對照與拆分見 `test-audit-2026-10/candle-removal.md`；`embedding_candle.rs` 刪除，共用的模型下載 / 驗證搬到 `ai/model_files.rs`，選引擎與分派搬到 `ai/embedding_engine.rs`（static 或 external）；`gpu_enabled`、`metal` feature 與 `vault-metal-backend` crate 拿掉；candle-core / nn / transformers、hf-hub 拿掉，static 模型改用 Hugging Face 的 `safetensors` crate 讀（連帶拿掉 candle-core 硬開的 C `onig` 建置）；文檔改成 in-app 只有 model2vec static。`PATHKEEP_STATIC_PARITY=1` 的 static 對照測試 2026-10-09 在 Modal 上跑過：新的讀檔與沒有 onig 的 tokenizer 跟 Python model2vec 的參考向量 cosine 最低 1.000000（含 CJK、emoji、罕見文字）。另外留著、分開做：`ReembedScope::WorkingSet`（只為 heavy 層存在）、`degrade_static_to_external` 到不了的分支、設定的 static 模型永遠拿預設模型的雜湊驗證。Ask 的「崩潰可續跑」：用戶 2026-10-09 決定改文檔（中斷的回答標成中斷、要重問），只保留重開對話讀得到的紀錄（引用、用量），沒人讀的步驟日誌不再寫。
  - [x] 5. 從不執行的測試（devtools-bridge、Vitest）進 gate 或刪；用時鐘當種子的測試改固定種子。
  - [x] 6. 補 E2E：Takeout / Safari 匯入、Ask（假的 OpenAI 相容 server）、連線測試、語意索引建置中斷再續、星號與筆記搜尋、og:image、備份後警告、搜尋排序。（2026-10-10 全部過 gate。）
    - 2026-10-10：Takeout 的 .zip（`takeout-import.spec`，見 Takeout 4）；Safari（`browser-import.spec`：另一台 Mac 的 `History.db`，每次造訪在自己那天〔`after:` / `before:` 按本機的日〕、頁面名稱是 Safari 最後存的標題〔最後一次沒有標題就用前一個〕、洞察說 Safari 不記開啟者、重看不重複）；筆記與星號（`history-tools.spec`：拉丁字與中文的筆記各找到那一頁，`note:` / `-note:`，改了筆記舊字就找不到；兩個設定檔的頁面加星，Starred、History 列上的星號與 `is:starred` 一致，拿掉一個重新整理後三處都沒有。History 列上的星號原本 `aria-hidden`，讀螢幕的人不知道哪一列加了星，改成有三種語言的「已加星」標籤。Starred 一頁 500 筆，翻到第二頁沒有驗：用介面加 500 個星不實際）；og:image 真的下載（`link-preview.spec`：本機的 HTTPS 網站，E2E 後端在 debug 建置裡信任 `tests/e2e/support/tls/ca.pem`〔`PATHKEEP_TEST_PREVIEW_SERVER_CA`〕，只放行 `https://127.0.0.1` 的連結預覽；圖片下載一次、之後不再問網站；圖片網址轉址到 169.254.169.254 在轉址那一步就停下）；搜尋排序（`search-ranking.spec`：詞在標題的頁面排在只在網址裡、但造訪更多更新的頁面前面；同標題的兩頁，最近造訪的在前）。備份後警告早就有（`backup.spec`「a run that left things out says why」）。語意索引建置中斷再續（2026-10-10 已寫、待 gate，`semantic-index.spec`）：E2E 的啟動腳本（`PATHKEEP_E2E_RESTART_FILE`）自己跑 worker sidecar、Vite 與一次 app 的建置，app 自己顧著：spec 建了重啟檔再 SIGKILL app（`/health` 回報 pid），腳本就在同樣的連接埠與資料上再開；沒有那個檔就照舊結束整個 run。索引送到本機的假 embeddings 服務（`support/fake-embeddings.ts`），它答完重建的第一個請求就扣住下一個，所以每次都殺在一半：Settings 顯示「N / 全部頁」，殺掉 app、放行，重開後建完、頁數等於重建前的目標，重開前已送出的頁（網址與標題）重開後一頁都沒再送（沒有從頭來）；接著 History 的語意搜尋用頁面的字找到它，日期篩選套在後端的每筆結果上（那頁在「今天」「昨天」出現與否照 fixture 那天有沒有造訪），補上 3 的「語意搜尋的篩選交給後端」那條 E2E（假服務的向量是雜湊進固定欄位的字數，有共同字的文字才相近）。寫的時候發現：設定裡用自己的 embeddings 服務時，Settings → AI 一直說「模型還沒下載」、不顯示索引進度；改成只有用 app 內建模型時才看下載。另兩個（gate 抓到）：換了 embeddings 服務後，app 快照用開 archive 時的設定讀索引狀態，剛用新服務建好的索引顯示「還沒有索引」，改成用存檔的設定讀；前一次建置結束後再按重建，佇列查詢快取著上一次的「閒置」，新的觀察一開始就被結束、看不到進度，改成只認觀察開始之後的回答。之後的 gate 又找到三個：Playwright 一個 project 裡的檔案按檔名跑，不照 `testMatch` 列的順序，「最後」的語意索引其實在 takeout-import 前面，重開的 app 鎖著 App Lock，後面的 spec 全卡在鎖定畫面；語意索引改成自己一個 project，排在 change 之後，「先跑」的 insights-time-zone 也是（它一直排第五、靠運氣過）；它真的先跑後抓到產品的問題：換時區重建是一個設定檔一個設定檔發佈，讀取在第一個發佈時就換過去，Settings 也在那時就說重建完了，之後讀到的是兩個時區混著的數字（柏林那天 52 筆，應該是 59），而且留在快取裡。改成後端另外回報還沒換過去的設定檔的時區（`rebuildingFrom`），Settings 等最後一個設定檔發佈才說完成，那時才丟掉快取（`insights-time-zone.md`）。共用的解鎖只看一眼鎖定畫面，app 剛啟動時兩樣都還沒畫出來就略過了，改成等鎖定畫面或主畫面出現。dev bridge 沒有 `estimate_reembed`，E2E 裡重建對話框永遠說不出頁數，補上。App Lock 的解鎖搬到 `support/app.ts` 共用。
    - 2026-10-09：Ask 與連線測試（`ask.spec`，`support/fake-model.ts` 是 127.0.0.1 上的 OpenAI 相容服務：給工具就呼叫 `search_history`、拿到結果就回一句固定的答案、串流照 OpenAI 的格式、錯的金鑰回 401）：在 Settings → AI 新增服務、連線測試、在 Ask 問、引用的頁面是 fixture 那頁、送出的請求帶金鑰與搜尋結果；錯的金鑰與沒有東西在聽的位址各說出原因。寫的時候發現本機位址的 API key 欄被停用，連要 key 的本機伺服器都設定不了，改成可不填。
  - [x] 7. `quality-matrix.md` 與 AGENTS.md 寫明什麼情況才寫 unit test；修 README 列的過期文檔。

- [x] **WORK-UI-WINDOW-ICONS-2026-10** — 視窗拖動、icon 一致、毛玻璃（用戶 2026-10-08；拖動、毛玻璃、12/24 小時制待用戶在桌面上看）
  - 讀先：`docs/design/ux-principles.md`、`design-tokens.md`、`screens-and-nav.md`、`ui-review-guardrails.md`；`src/app/shell/`；`src-tauri/tauri.conf.json` 與 capabilities。
  - [x] 1. 視窗從頂部的空白處都能拖動（2026-10-08）：每個捲動畫面頂端 28 px、頁首與工具列與側欄的空白處、主面板外圍、鎖定與啟動畫面的背景；按鈕、輸入框、連結照常可點。拖動本身 E2E 驗不到，待用戶在桌面上試。
  - [x] 2. Icon 一致：Insights 的網站、瀏覽器與設定檔、搜尋引擎等大多沒有 icon，整個 app 都有「有現成 icon 卻不顯示」的情況。2026-10-08 已寫、待 gate：Insights 與 Ask 的網站改用 `SiteIcon`，沒有造訪可查時用網站自己的 icon（新命令 `load_site_favicons`：網站本身的主機，再 www.）；搜尋引擎帶上它的網站（`EngineRanking.site`）；Insights 的各瀏覽器卡、設定檔篩選、page 畫面與 History 詳情的瀏覽器加圖示；fixture 的 Chrome 加 `Favicons`，`insights.spec` 驗有 icon 的網站顯示真的 icon、沒有的顯示字母。
  - [x] 4. 用戶在真實資料上看到的問題（2026-10-09，截圖；都已改並過 gate，2026-10-10 在真實資料上量過搜尋 trail；毛玻璃要用戶在桌面上看）：
    - 兩欄的卡片按列對齊，短的那張被撐高，留下大片空白（最常瀏覽、反覆打開的頁面、在網站之間怎麼走）。2026-10-09 已寫、待 gate：這三張的清單填滿卡片剩下的高度（至少原本的列數），旁邊那欄多高就多顯示幾列、其餘捲動；反覆打開的頁面讀 20 筆。
    - 清單裡的佔比長條在比例很小時只剩圖示後面一顆小圓角塊，像畫壞了；捲動清單的頂端直接切掉一列，底部有漸層頂部沒有。2026-10-09 已寫、待 gate：長條改成數字旁的一條短軌道（相對清單第一名）；捲動後頂端也有漸層。
    - 有網站顯示成別的網站的圖示（`load_site_favicons` 或 SiteIcon 的對應錯了）。原因未明；`insights.spec` 改成驗每個網站的 icon 就是 fixture 存給它的那張（之前只驗有 icon），看 gate 能不能重現。gate 沒重現（fixture 每個主機只有一種 icon、測試直接開 Insights）。找到兩個原因，2026-10-09 已寫、待 gate：(1) 網站的 icon 取「該主機任一頁最新存的 icon」，一個主機有多種產品時（Google 的主機有地圖、雲端硬碟）就是最後打開的那個產品的；改成首頁的 icon，沒有首頁就取最多頁共用的；(2) 前端的 icon 快取以網站為鍵，History 的列用「那一頁」的 icon 填進去（轉址、登入頁可能是別的網站的），之後 Insights 就沿用；網站自己的 icon 改用另一個鍵。fixture 給 GitHub 的一個 issue 頁另一張較新的 icon，`insights.spec` 先在 History 看到那頁的 icon，再到 Insights 驗 GitHub 仍是自己的。
    - 反覆打開的頁面裡有同名的不同頁面，分不出來。已寫、待 gate：標題旁附網站，同名時附網站與路徑，圖示用網站的 icon。
    - 各瀏覽器對比：Takeout 匯入顯示成原始的 `takeout · Imported browser history`；「只在這裡」列出擴充功能的 id。已寫、待 gate：Takeout 匯入寫成 Google Takeout（`profileLabel`，各處設定檔名稱都走它）；只有 http(s) 網頁算網站（`m5-taxonomy-v4`），擴充功能頁面算進總數但不進網站排名、網站數、新網站與路線。
    - 探索還是專注：「一半的瀏覽集中在 4 個網站」配上滑桿在「很多網站」那端，自相矛盾（滑桿是 1 − HHI，幾乎人人接近 100）；全部時間時「N 個網站是第一次去」等於所有網站。已寫、待 gate：滑桿改用「多少網站佔了一半瀏覽」的對數刻度（1 個 = 0，64 個以上 = 100）；全部時間不寫第一次去的網站數。
    - 搜尋得怎麼樣「每次搜尋打開 23 個頁面」偏高；「試了好幾次的搜尋」把 "this" 這種詞算成一組、改寫 31 次。"this"：已寫：停用詞從 24 個換成完整的英文虛詞與網址片段，改寫、query family、搜尋詞都用（`structural-rebuild-v4`）。23 頁：trail 把同一 session、`TRAIL_GAP_MS` 內的每個造訪都收進來，不管是不是從這次搜尋點過去的；已定案的 `deterministic-intelligence.md` §5.4 寫的是只吸附相關的造訪（referrer 鏈、trail 裡已有的網站、研究型頁面），「接續多筆 visits 與現有 group 無關」就結束。要照規格改（影響 search effectiveness、landings、compare sets、refind 的搜尋到達、friction），在真實資料上量改前改後。2026-10-09 已寫、待 gate：從 trail 的造訪點開、在 trail 去過的網站、或標題與搜尋共用詞才算進 trail，連續 3 個不相關就結束（`structural-rebuild-v5`）；compare sets 的走訪改成 trail 之間夾著其他頁面也不斷開。2026-10-10 在用戶真實資料的新副本上量（本機、只數）：最常用的搜尋引擎 8,448 次搜尋，每次改寫 0.10 次、打開 4.1 頁（截圖時是 23 頁）；其他引擎 1.7–4.1 頁（搜尋太少的幾個不算）。
    - 毛玻璃看得出半透明但很淡，要更明顯。已寫、待 gate：毛玻璃時視窗與面板的底色更淡；macOS 改用 sidebar 材質（比 window background 透更多桌面）；不再跟著視窗是否在前景變成不透明。
  - [x] 5. 時間用 12 或 24 小時制跟作業系統走（用戶 2026-10-09：偏好 12 小時制）。2026-10-09 已寫、待 gate：`system_clock` 命令讀系統設定（macOS 用 `NSDateFormatter` 的 "j" 樣板、Windows 讀使用者的短時間格式、Linux 不回答時跟語言）；Settings → General「時間格式」；所有時刻與小時刻度走同一個格式化；`clock.spec` 驗切換與重新整理後仍在。WebView 的 `Intl` 只看語系，不看系統的「24 小時制」開關：macOS 讀 `AppleICUForce24HourTime` / `AppleICUForce12HourTime`，Windows 讀 `HKCU\Control Panel\International` 的 `sTimeFormat`，傳給前端的格式化；Settings → General 加「跟隨系統 / 12 小時 / 24 小時」。所有顯示時刻的地方都走同一個格式化。 （桌面上的系統設定待用戶看）
  - [x] 3. 半透明毛玻璃：UI prototype 一直是半透明毛玻璃視窗（`ux-principles` 也這樣寫），實作卻在 body 畫 prototype 的桌布漸層（`--wall`）當視窗底色。2026-10-08 已寫、待 gate：Settings → General → 視窗（不透明 / 毛玻璃，只在 macOS 與 Windows 出現），毛玻璃時視窗透明、用系統材質（macOS under-window vibrancy、Windows Mica），body 不再畫漸層；預設不透明。要用戶在桌面上試（E2E 的瀏覽器裡沒有原生視窗）。 （桌面上待用戶看）

- [x] **WORK-TAKEOUT-FLOW-2026-10** — Google Takeout 的匯入流程要夠好、指示要清楚（用戶 2026-10-09）
  - 讀先：`docs/features/archive.md`「Google Takeout 導入」、`docs/design/ux-principles.md`、`screens-and-nav.md`；`browser-history-parser/src/takeout/`；`src/features/backup/` 的匯入卡。
  - 現況：只匯入 Chrome 產品的 `History.json`（`BrowserHistory.json`、德文 `Verlauf.json`）。「我的活動 → Chrome」的 JSON / HTML（Takeout 給「我的活動」的預設格式是 HTML）只標 `needs-review`、不匯入；其他語言的檔名只認得德文與中文的「我的活動」。匯入卡只寫「從 Google Takeout 匯出檔匯入更早的歷史記錄」，`archive.md` 要的「第一屏講清楚要哪種 Takeout、怎麼確認 zip 裡有」沒有做。
  - 2026-10-09 初查（公開資料，未用真實匯出驗證）：Chrome 產品的歷史是 `Chrome/History.json`（舊稱 `BrowserHistory.json`），頂層 `Browser History` 陣列，`time_usec` 是微秒；有人觀察只回溯約一年。「我的活動」裡的 Chrome 紀錄跟著帳號的「網路和應用程式活動」保留（3 / 18 / 36 個月自動刪除，或一直保留），可能比 Chrome 產品的歷史久得多，但只有開了同步並勾選「包含 Chrome 記錄」才有；可選 JSON 或 HTML，HTML 的時間是依帳號語言寫的文字。
  - [x] 1. 用真實的匯出確認上面這些（檔名在各語言下的樣子、「我的活動」JSON 每筆的欄位、HTML 的時間格式），寫進 `archive.md`。2026-10-09 用用戶的樣本看了結構（只看欄位與格式，不看內容）：只有 `我的活動/Chrome/我的活動.json`（繁中帳號的檔名），一個 109,644 筆的陣列；每筆有 `header`、`title`、`time`、`products: ["Chrome"]`，多數有 `titleUrl`、部分有 `activityControls`。`time` 是 UTC 的 ISO 8601（`2025-…T…Z`，多數帶毫秒），本身與時區無關；`title` 是英文的「Visited …」（238 筆是沒有網址的「Used Chrome」），帳號語言是中文但前綴仍是英文；`titleUrl` 有 87,139 筆包在 `https://www.google.com/url?q=…` 的轉址裡，要解開才是真正的網址。涵蓋 2025-04 到 2026-04 一年。v0.3 的 parser 會讀 `titleUrl`，但時間只認 `visitTime` / `timeUsec` / `time_usec` / `visitedAt`、不認 `time`，也不解轉址：要確認用戶當時匯入的那份在真實 archive 裡變成了什麼（只數 `google.com/url?q=` 的造訪數，不看內容）。 （寫進 `archive.md` 與 trade-off）
  - [x] 2. 決定要不要匯入「我的活動 → Chrome」（JSON；HTML 只認出來並教用戶改選 JSON）。`archive.md` 現在寫 Chrome-first、不匯入；要改就寫 trade-off，問用戶。 **用戶決定（2026-10-09）**：匯入 JSON（跟 Chrome 歷史去重、沒有 opener）；HTML 只認出來並請用戶改選 JSON。推翻 `archive.md` 的 Chrome-only，先寫 trade-off 文檔。真實的匯出樣本在用戶桌面 `chrome 導出/Takeout Chrome json`（只在本機讀結構與欄位、不印內容、不可刪；跟用戶真實 archive 大量重疊，因為舊版就是匯入這份）。
  - [x] 3. 匯入卡的說明：在 Takeout 要勾哪個產品、選哪種格式；預覽時說出 zip 裡找到了什麼、哪些沒匯入以及為什麼（例如「這是『我的活動』的 HTML，請改選 JSON」）。三種語言。2026-10-09 已寫、待 gate：拖放區下可展開的步驟（全部取消選取、勾 Chrome、.zip、不用解壓縮）；匯出裡有「我的活動 → Chrome」時寫明不讀、請改勾 Chrome；什麼都沒找到時說該怎麼匯出。`takeout-import.spec` 的資料夾加了「我的活動」的 HTML（同樣的標題前綴，匯入就會被搜到），另驗只有「我的活動」的匯出。2 定案後再調整文案。
  - [x] 4. E2E：用真實形狀的 Takeout（含其他產品、HTML、別的語言）走一次。 2026-10-09：`takeout-import.spec` 的資料夾有「我的活動」的 HTML、搜尋的「我的活動」JSON、JSON Lines、索引頁，都不匯入；繁中帳號資料夾的「我的活動」JSON 匯入。2026-10-10：加一個照 Google 寄出的樣子做的 .zip（`Takeout/` 下有 Chrome 的 `History.json`、書籤、搜尋引擎，「我的活動」的 JSON 用印尼文帳號的資料夾名、在 zip 裡列在最前），每次造訪算一次、「我的活動」的副本記成已在 archive，重匯不重複。寫的時候找到：同一個匯入裡「我的活動」先寫，一次造訪會被卡片算成兩筆新的；改成先寫 Chrome 歷史（按代表的順序排檔案），zip 的檔案也照檔名排。
  - 2026-10-09 我的活動（JSON）匯入：解析器依內容辨識（各語言的資料夾名都行；`products` 含 Chrome 才算），解開 Google 的轉址、去掉 `Visited `、時間取 `time`，「Used Chrome」與其他產品的紀錄不是造訪（寫進解析警告）；重匯的鍵不含在檔案中的位置，之後的匯出不會重複。進自己的來源 `takeout::my-activity`（介面上「Google Takeout · 我的活動」），跟 Chrome 歷史同一批、一起復原；匯入後兩個來源的洞察都重建。HTML 仍只認出來，卡片改說請改為 JSON。用戶樣本解析出 109,406 次造訪（另 238 筆「Used Chrome」），與樣本的筆數相符。E2E：`takeout-import.spec` 的繁中資料夾「我的活動」JSON。
  - [x] 5. 同一次造訪只算一次（用戶 2026-10-09 決定 C，做法 `docs/architecture/same-visit-across-sources.md`）。真實資料副本上量過（只數）：樣本的 109,406 筆有 109,367 筆在舊版匯入的 Takeout 裡、同網址同一毫秒；本機 Chrome 與舊 Takeout 兩邊都有的約 12,400 筆，洞察各算一次。`visits.same_as` 與「被代表的副本用 `reverted_at` 隱藏」；寫入時連（備份與匯入，兩個方向都換代表）、復原讓次好的副本算、恢復時重連、舊格式轉換時一次連完；匯入卡多一行「已從別的來源進了存檔」；History 詳情寫「Google Takeout 也記下了這些造訪」；備份與匯入把被換掉代表的來源加進洞察重建。測試 T3（兩種順序）、T8（三個來源）、T9（復原與恢復）、T10（洞察等於只有一份）、E2E（「我的活動」裡是 Chrome 已有的造訪）。2026-10-10 量過（same-visit 文檔 §4）：14.4M 上匯入 100 萬筆瀏覽器已有的造訪 699–719 s，比不重疊的 1,000–1,048 s 快；晚 5 秒、每筆查不到再整筆寫的 1,000 s，查找的成本小到量不出來；副本上轉換時的連結 6.7 s，藏 12,416 筆，總數與洞察都是 374,850；再匯入「我的活動」109,367 筆連上、39 筆新的。量的時候找到並修好：指向新代表的那句 UPDATE 沒寫 `same_as IS NOT NULL`，每筆讀遍整個 archive（副本上十分鐘沒跑完），`same_visit_tests.rs` 檢查每句的查詢計畫。

  - [x] 6. Takeout 匯入的速度（2026-10-10 bench，`archive_scale_bench/turso_same_visit.rs`，Modal）：14.4M 的 archive 上匯入 100 萬筆 Takeout 紀錄（不跟任何來源重疊、不查同一次造訪）要 930 s，每筆約 0.93 ms（同一個 bench 再跑一次 1,000 s）；照這個速度 14.4M 的一次性匯入要約 3.7 小時。跟同一次造訪無關，是匯入本身（每筆網址的 upsert、搜尋文件的文字與計數）。先量清楚時間花在哪一步，再改。2026-10-10 量了（14.4M 上匯入 20 萬筆、GDB 每秒取樣一次，`scripts/profile-native.py`）：archive 的寫入執行緒 92% 時間在忙，是瓶頸（Tantivy 在別的執行緒追索引）。忙的時間裡：網址 upsert 21%（含 `INSERT … RETURNING` 讀完一列就 reset、由 reset 收尾的 12%）、寫造訪 15%、按頁更新搜尋文件 11%、commit / WAL / checkpoint 約 20%（一批 1 萬列，是資料量本身），**還有約 10% 是 vault-store 每次呼叫都把 SQL 重新切詞、轉大寫檢查一遍**——同一段 SQL 的檢查結果只跟文字與讀寫有關。已改：每條連線記下每段 SQL 的檢查結果（`statement_cache.rs`，讀寫分開記、拒絕的不記），`restrictions.rs` 驗記下之後讀的那邊仍拒絕寫、拒絕的每次都拒絕。重量（同一個 bench，100 萬筆）：不重疊的 990 s（之前兩次 1,000 / 1,048 s）、瀏覽器已有的 698 s（之前 699 / 719 s），在兩次執行的差異之內——取樣裡的 10% 沒有變成看得到的時間。留著：它少做重複的事、不改行為。剩下的都是每列的引擎工作（upsert、寫造訪、搜尋文件、commit），一般 Takeout（Chrome 歷史約一年、「我的活動」用戶的樣本 109,406 筆在副本上 85 s）幾分鐘內完成；1440 萬筆的一次性匯入約 4 小時，背景跑、有進度、可以繼續用 app。要再快得改寫入方式，另列 `WORK-IMPORT-BULK-WRITES`（BACKLOG）。

- [x] **WORK-SITE-IDENTITY-PSL** — 一個「網站」照瀏覽器的方式切（用戶 2026-10-09 決定，原在 BACKLOG）
  - 讀先：`vault-core/src/visit_taxonomy/url.rs`（`registrable_domain_for_host`）、`docs/architecture/data-model.md`（pages / facts 的 `registrable_domain`）、`deterministic-intelligence.md` §5.2。
  - 決定：用公共後綴清單的完整清單（含私有段），跟瀏覽器的 site isolation 一樣：`rust-lang.github.io`、各個 `*.vercel.app`、`*.blogspot.com` 各算一個網站。
  - 2026-10-09 發現：app 其實沒有用任何公共後綴清單。`url.rs` 的 `IcannList::default()` 是空的（`publicsuffix` crate 不內建清單資料），所以一直是「最後兩段」加一個手寫的 11 個兩段後綴（`co.uk`、`com.tw`…）；BACKLOG 原本寫「用 ICANN 段」是錯的。要照瀏覽器切就要有清單資料：(a) 從 publicsuffix.org 下載 Mozilla 維護的 `public_suffix_list.dat`（約 250 KB）放進 repo、附更新腳本，`List::from_bytes` 載入；或 (b) 加 `psl` crate（把清單編進程式碼，stars 遠少於 6k，要寫風險評估）。兩者都要用戶同意（下載檔案 / 新依賴），待問。
  - 2026-10-10 用戶決定：用已經依賴的 `publicsuffix` crate，清單從 publicsuffix.org 下載後放進 repo（`vault-core/vendor/publicsuffix/`，`bun run update:public-suffix-list` 更新），不加 `psl`。查證：Ente 的 Rust 依賴（`rust/Cargo.lock`）裡沒有 `psl` 或 `publicsuffix`。
  - [x] 1. 改 `registrable_domain_for_host` 與所有分網站的地方（archive 的 `pages.registrable_domain`、facts、rollup、網站規則的比對、History 的網站篩選、favicon 的同網站判斷）；archive 已存的值重算（Turso 格式未發佈，舊版轉換時就用新值）；按 registrable domain 寫的網站規則逐條檢查。2026-10-10 已寫、待 gate：完整清單（兩段）切網站，IP 位址、單一標籤與本身是公共後綴的主機是自己的網站；所有分網站的地方本來就都經過這個函式（archive 的頁面、洞察、網站規則、星號、轉換），History 與 favicon 沒有自己的切法。1,060 條網站規則裡 `readthedocs.io`、`githubusercontent.com` 本身是公共後綴（私有段），照新切法它們底下每個主機各是網站、規則就碰不到：規則比對改成走到網站擁有者在 ICANN 段下註冊的網域（`tokio.readthedocs.io` → `readthedocs.io`），不會到 `co.uk`。URL 規則版本 v2 加上清單版本，洞察整個重建。archive 新增 `archive_meta` 記下頁面用哪一版清單切，開啟時版本不同就在背景重切一次、只改有變的頁（`archive::sites`），轉換時直接記下。舊版替 `*.github.io` 加的整站星號存成 `github.io`，不再涵蓋頁面（`recall.md` 寫明）。用戶真實資料的副本上（只數）：198,154 頁裡 3,755 頁（1.9%）換到另一個網站，網站數 4,818 → 5,251。
  - [x] 2. E2E：fixture 裡兩個 `*.github.io` 網站在 Top sites 與網站頁各算一個；`insights.spec` 的 `site()` 改用同樣的清單。2026-10-10 已寫、待 gate：fixture 加一個固定的 `mio-rs.github.io`（不動亂數產生的造訪）；`insights-drill.spec` 驗兩個 github.io 網站的頁面各只算自己的造訪與頁數；三個 spec 的 `site()` 改用 `support/public-suffix.ts`，讀同一份清單。
  - [x] 3. 舊的整站星號跟著切開（用戶 2026-10-10 決定：星到它原本涵蓋的每個網站）。舊版存成 `github.io` 的整站星號，照新切法不再對到任何頁面。重切之後（`archive_meta` 另記一個版本，舊格式轉換完第一次開也會做），把它換成它底下每個造訪過的網站的星號，沿用原本的時間與設定檔；使用者已經星過的網站保留自己的；它自己的網站還有頁面就留著（`amazonaws.com` 與 `bucket.s3.amazonaws.com`）；底下什麼都沒有的不動。不放在轉換裡做：轉換會用舊檔驗證 `star` 表，中斷後續跑時會對不上。`sites_tests.rs` 驗這幾種與重跑不變。

- [x] **WORK-IMPORT-BULK-WRITES** — 大的一次性匯入（2026-10-10 從 BACKLOG 搬上；原從 `WORK-TAKEOUT-FLOW-2026-10` 6 拆出）
  - 讀先：`docs/architecture/store-schema.md`、`data-model.md`、`same-visit-across-sources.md`、`turso-migration-design.md`、`ipc-performance.md`；bench `vault-worker/tests/archive_scale_bench/turso_same_visit.rs`，取樣 `scripts/profile-native.py`。
  - 現況：14.4M 的 archive 上匯入每筆約 1 ms（100 萬筆 990–1,048 s），1440 萬筆要約 4 小時。取樣（`scripts/profile-native.py`）：archive 的寫入執行緒 92% 忙；網址 upsert 21%（含 `INSERT … RETURNING` 讀完一列再 reset 的收尾）、寫造訪 15%、按頁更新搜尋文件 11%、commit / WAL / checkpoint 約 20%，其餘是引擎每列的工作。
  - 方向（每一項先在同一個 bench 上量）：多列一次 `INSERT`、少用 `RETURNING`（先查再寫）；整個匯入結束才按頁重算一次搜尋文件，而不是每批；大匯入時先不維護次要索引、寫完再建。
  - 目標：1440 萬筆的一次性匯入在目標機上明顯少於現在的 4 小時，記憶體與 UI 照舊。
  - 步驟：
    - [x] 1. 每個方向先在同一個 bench（14.4M 上匯入 100 萬筆，Modal）上單獨量，留下有用的；記進 `ipc-performance.md`。2026-10-10（`ipc-performance.md` §12，舊版與新版同時跑在兩個 sandbox）：舊版 948 / 933 s；一個 chunk 一個交易（網址與造訪同一交易、每頁的搜尋文件寫一次、網址 id 直接交給造訪、頁面先查再寫）699 s；再把每筆的 `INSERT … RETURNING` 換成一般語句 432 s——取樣發現 Turso 為了 `RETURNING` 每次開一個暫存表，`temp_store=FILE` 下就是每筆兩個新的加密暫存檔（`Session::insert` 讀連線的 last rowid）。14.4M 的一次性匯入約 3.7 → 1.7 小時。不做的，理由也寫在 §12：整個匯入完才重建搜尋文件（匯入中的頁面找不到，違反搜尋必須全域）；大匯入時拿掉次要索引（app 匯入中照常要用，14.4M 重建索引本身就很久）；多列 `INSERT`（沒有 `RETURNING` 就分不出哪幾列是新的，目標已達）；每批之後的 checkpoint 在取樣裡看不到，不動。同樣的暫存檔問題在別處（洞察讀取的 `IN (SELECT …)`、洞察追加、復原）另列 BACKLOG `WORK-EPHEMERAL-TEMP-FILES`；Takeout 中斷後從頭再讀另列 `WORK-TAKEOUT-RESUME`。
    - [x] 2. 匯入的結果跟現在逐列寫的一樣：同一份輸入在兩種寫法下 archive 的造訪、網址、搜尋文件與同一次造訪的連結相同（先寫下會怎麼錯，再寫測試）；中斷後續跑、復原照舊。2026-10-10：`archive::ingest::import_equivalence` 先寫下會怎麼錯、在舊程式上通過，再改：21,000 筆 Chrome 歷史加「我的活動」（三個 chunk）疊在瀏覽器備份上，網址跨 chunk、改寫的標題、同一微秒、兩種副本；檢查中斷後重跑、復原再恢復都跟一次跑完一樣，並印出每張表的 digest。舊程式與每一步改動後的 digest 完全相同。`Session::insert` 在 vault-store `statements.rs` 驗被忽略的插入不回報上一列的 id。
    - [x] 3. E2E：`takeout-import.spec` 照舊全過；大匯入的進度與取消照舊。（`bun run check` 全過，E2E 69 條；取消與已提交的進度在 `turso_write_path.rs` 的 `cancelled_import_keeps_batch_identity_and_committed_progress`。）
    - [x] 4. 文檔（`store-schema.md` 若改了索引的建法）、CHANGELOG。索引沒改；`ipc-performance.md` §12，寫入模型回到 `turso-migration-design.md` §5 本來寫的「每批一個交易」。

- [x] **WORK-TEST-LINK-MEMORY** — `cargo test --workspace --all-targets` 連結時記憶體逼近 32 GB（2026-10-10 從 BACKLOG 搬上）
  - 讀先：`docs/plan/program/quality-matrix.md`、`.modal-offload.toml`、`.github/workflows/ci.yml`、`src-tauri/Cargo.toml` 的 profile。
  - 現象：Modal 上 8 核 32 GB 的 gate 兩次在連結測試執行檔時被 OOM 殺掉（rust-lld 每個 4–5 GB、幾個同時連），改用 48 GB 才跑完。同樣的指令在 CI 或開發機上也可能撞到。
  - 方向（要量了再定）：測試建置的 debug info 降到 `line-tables-only`（backtrace 仍有行號）、或限制同時連結的數量；比較兩者對建置時間、記憶體峰值與除錯的影響。
  - 步驟：
    - [x] 1. 在 Modal 上量：現在、`line-tables-only`、限制同時連結數，各自的建置時間、記憶體峰值；backtrace 是否仍有行號。2026-10-11（8 核、48 GiB，三個 sandbox 同時；改動工作區所有原始檔後重建全部測試執行檔，每 0.5 秒取一次已用記憶體）：完整 debug info 76 s、峰值 20.6 GiB、`target/debug` 68 GB；`line-tables-only` 22 s、13.7 GiB、29 GB；`split-debuginfo=unpacked` 22 s、13.8 GiB、31 GB。三者 backtrace 都有檔名與行號。限制同時連結數沒量：cargo 只能限制全部工作數，編譯也一起變慢，而 line tables 已把連結的記憶體與時間都降下來。選 `line-tables-only`：跟 split 一樣快，各平台都能用（Windows MSVC 不支援 unpacked），target 最小（本機 `desktop:dev` 也省 SSD）；代價是除錯器看不到區域變數。
    - [x] 2. 照量到的改；`bun run check` 回到 32 GB 跑得完，`.modal-offload.toml` 與 CI 對齊。`src-tauri/Cargo.toml` 的 `[profile.dev] debug = "line-tables-only"`（測試沿用 dev）；`.modal-offload.toml` 本來就是 32 GiB，CI 不另設。gate 在 32 GiB（沒有 `--memory-gib 48`）全過，改了 profile、全部重新編譯的最壞情形下整個 gate 峰值 13.1 GiB。
    - [x] 3. 文檔（`quality-matrix.md` 若 gate 的環境要求變了）、CHANGELOG。gate 的環境沒變（`quality-matrix.md` 本來就沒寫記憶體），理由與數字寫在 `Cargo.toml` 的註解。

- [x] **WORK-INSIGHTS-REOPENED-KPI** — 「重新打開的頁面」KPI 數的不是範圍內打開的頁（2026-10-11 從 BACKLOG 搬上；2026-10-10 E2E 截圖看到）
  - 讀先：`docs/features/intelligence.md`（KPI 列）、`docs/features/deterministic-intelligence.md`（refind 的定義）、`docs/design/screens-and-nav.md` §Insights、`docs/architecture/ipc-performance.md` §11、`docs/architecture/insights-time-zone.md`。
  - 現象：沒有任何造訪的一天（day 頁 2026-09-29，頁面瀏覽 0），KPI「重新打開的頁面」寫 58；同一頁的「回來再看的頁面」卡說這天沒有。
  - 原因：`count_refind_pages_in_range` 數的是 `refind_pages_rows` 裡第一次與最後一次造訪的區間跟範圍重疊的頁，不管範圍內有沒有打開過。
  - 要改成範圍內打開過、而且是「不只一天打開」的頁（跟 day 頁的卡同一個定義），並在 14.4M 上量一年與全部時間的代價（可能要按日存好）。
  - 步驟：
    - [x] 1. 寫下定義與會怎麼錯（範圍內沒打開過的頁、只在範圍內打開一天的頁、跨範圍邊界的頁、各設定檔與「所有瀏覽器」、時區的日子），再改 KPI 列與 day 頁的數。2026-10-11：定義跟 day 頁「回來再看的頁面」同一批——範圍內某一天被打開過的 refind page（不只一天、不只一條 trail 或不只一次直接輸入打開的頁；只寫「不只一天」會比卡片窄，兩者對不上），所有瀏覽器時同一頁算一次。建置本來就算出每頁的日子來數 `cross_day_count`、算完就丟；現在存下來，KPI 與 day 頁的卡都從它讀，同一個定義（存法見步驟 2）。`structural-rebuild-v11` 讓既有的洞察重建。`intelligence/tests/reopened_pages.rs` 驗沒有造訪的一天在某頁的區間內是 0、只靠直接輸入算的頁算、只開一次的不算、KPI 等於卡片列的；`append_aggregates.rs` 把新表納入「追加等於完整建置」。
    - [x] 2. 在 14.4M 上量一年、全部時間與自訂範圍的代價；預設範圍走快照，要的話按日存好。2026-10-11（`ipc-performance.md` §13）：先做的一頁一天一列，`habits` 形狀上 digest 一年 3.3 s、全部時間 10.8 s，自訂一年第一批 1.74 → 5.6 s，超過目標，改掉：一個設定檔一天一列（`refind_day_pages_rows`，當天的頁是排序過的 64 位元 key），範圍讀的是天數。新舊在 `cycle` 形狀同時跑：digest 一年 1,107 → 418 ms、30 天 162 → 43 ms，自訂一年第一批 34.0 → 32.5 s，完整建置 5,612 → 5,704 s，追加 1 萬筆 182 → 182 s；`habits`：自訂一年第一批 2.0 s、digest 141 ms。
    - [x] 3. E2E：照 fixture 手數範圍內「不只一天打開」的頁，對 KPI 列與 day 頁（含沒有造訪的那天是 0）。fixture 的造訪不帶直接輸入與 trail 的完整資訊，手數會變成照抄規則；改驗 day 頁的 KPI 等於卡片列的（卡片只列前五）、fixture 裡沒有造訪的一天是 0（`insights-drill.spec`）。
    - [x] 4. 文檔、CHANGELOG。（`deterministic-intelligence.md` §5.7、`screens-and-nav.md`、`data-model.md`、`store-schema.md`、`ipc-performance.md` §13。）

- [x] **WORK-EPHEMERAL-TEMP-FILES** — 每個用到暫存表的查詢都新開一個加密暫存檔（2026-10-11 從 BACKLOG 搬上；`WORK-IMPORT-BULK-WRITES` 取樣時找到）
  - 讀先：`docs/architecture/ipc-performance.md` §11–12、`docs/architecture/research/2026-10-turso-archive-reads.md`、`docs/architecture/turso-migration-design.md`、`vault-store` 的 `query_plans.rs`、Turso 0.8.1 `vdbe/execute.rs` 的 `op_open_ephemeral`。
  - 現象：Turso 0.8.1 的 `OpenEphemeral` 每次執行都 `TempFile::with_temp_store`：建一個暫存目錄、開一個檔（我們的 `vault_crypto::temp_io` 加密、取亂數）、寫第一頁（`vdbe/execute.rs` op_open_ephemeral）。我們設 `temp_store=FILE`（大的排序不放記憶體）。用到暫存表的有 `RETURNING`、物化的 `IN (SELECT …)`、`UNION` 等；排序與 hash join 只在溢出時才開檔，不受影響。匯入每筆造訪與網址原本各一次（`INSERT … RETURNING`），拿掉後 14.4M 上 100 萬筆從 699 s 變 432 s。
  - 還有的：洞察的讀取多半寫 `generation IN (SELECT … FROM intelligence_generations)`，若被物化，每個查詢開一次檔；Insights 追加的 `path_flows_rows` upsert 每條路線 `RETURNING`（每次追加約 4,800 條）；復原匯入每個網址 `UPDATE … RETURNING`。macOS 上建檔比 Linux 慢，也是 SSD 的寫入。
  - 方向：先用查詢計畫找出每個熱路徑的 `OpenEphemeral`，量 macOS 上每次的成本；能改寫的改寫（`Session::insert` 取代 `RETURNING`，子查詢改成先讀出值再帶參數），改不了的再看暫存表能不能放記憶體而排序仍溢出到檔案。
  - 步驟：
    - [x] 1. 用查詢計畫列出每個熱路徑（洞察的兩批與各卡、History、搜尋、追加、復原）哪些語句會開暫存表，各執行幾次。2026-10-11：`vault_store` 開了查詢計畫記錄時，也用 `EXPLAIN` 看每次執行的語句會不會開暫存表（`Store::take_ephemeral_tables`）。`vault-core/tests/ephemeral_tables.rs` 走匯入、建置、追加、三種範圍、day、History、復原與恢復：復原與恢復 400 個網址 806 個暫存檔（每個網址一個 `UPDATE … RETURNING`）、追加 432（每條路線一個 upsert `RETURNING`，165）、建置 267（暖快照的讀取）、一個範圍的兩批 44、全部時間 3、day 16、History 搜尋 2。Turso 連 `IN (…)` 常數列與參數列都開暫存表。
    - [x] 2. 量一次暫存表的成本（Linux 在 Modal；macOS 在本機只量這一項）。macOS（用戶這台，只量檔案系統）約 150 µs：目錄 71 µs、檔案 66 µs；Modal 約 130 µs（匯入的差反推）。
    - [x] 3. 改寫熱路徑上的；加一個查詢計畫的回歸測試，擋熱路徑再出現暫存表。每列跑一次的改掉：復原與恢復先讀會變的造訪再改（806 → 6）；追加的路線 `INSERT OR IGNORE`（`Session::insert`）加按鍵更新、指名主鍵的索引（432 → 267）；匯入在 `WORK-IMPORT-BULK-WRITES` 已改。讀取不改：52 處加 16 個 view 的 `generation IN (SELECT …)`，一個現算範圍 44 個、約 7 ms，全部時間走快照 3 個，改寫每個讀取划不來。`ephemeral_tables.rs` 擋任何語句在一步裡開超過 50 次（fixture 讓每列一次的語句跑幾百次）。
    - [x] 4. 文檔、CHANGELOG。（`ipc-performance.md` §14、`vault-store/README.md`、`research/2026-10-turso-archive-reads.md`。）

- [x] **WORK-TAKEOUT-RESUME** — 中斷的 Takeout 匯入從頭再讀（2026-10-11 從 BACKLOG 搬上；2026-10-10 `WORK-IMPORT-BULK-WRITES` 盤點時找到）
  - 讀先：`docs/features/archive.md`（匯入）、`docs/architecture/takeout-my-activity-tradeoff.md`、`docs/architecture/same-visit-across-sources.md`、`docs/architecture/store-schema.md`（`import_batches`、`profile_watermarks`）；`takeout/import_flow.rs`、`takeout/payload_import.rs`、解析器 `browser-history-parser/src/takeout/`。
  - 現象：Takeout 匯入每個檔案都從 `Watermark::default()` 開始（`takeout/payload_import.rs`），存下的 `profile_watermarks` 從不讀回；中斷後再匯入是新的一批、從第一筆重新解析，已寫入的前段靠 `INSERT OR IGNORE` 擋掉重複，但每筆仍付網址 upsert 與搜尋文件的成本。14.4M 的匯入在後段中斷，重來幾乎等於整個重跑。
  - 方向：每個檔案記下已提交到第幾筆（跟批次同一個交易），重新匯入同一份檔案時從那裡接著讀；匯入卡說明是接著上次的。先寫下會怎麼錯（檔案換了、同名不同內容、兩種格式交錯）再做。
  - 步驟：
    - [x] 1. 寫下會怎麼錯（檔案換了、同名不同內容、兩種格式在同一份匯出、中斷在一個 chunk 的中間、上次的批次已被復原），決定「接著上次」的條件與記在哪裡。2026-10-11：不記「讀到第幾筆」。每筆造訪本來就有內容鍵（來源造訪 id、指紋），重讀一次是冪等的；另記一個位置是第二份真相，檔案換了或同名不同內容時會指錯，要確認檔案沒變得整份讀過（雜湊），JSON 陣列也沒辦法不解析前段就從中間讀起，兩種格式的匯出還要兩個位置。改成：同一個來源（種類＋路徑）最近一次 `interrupted` 的批次被接著做——寫進同一批、狀態回到 running，一次匯入就是一批，撤銷時一起撤。已完成或已撤銷的不重新打開（再匯入是新的一批、全是重複）。中斷在 chunk 中間沒有問題：一個 chunk 一個交易，要嘛整個寫了、要嘛整個沒寫。檔案換了：新的紀錄寫進同一批，之前寫的留在這批。瀏覽器檔案匯入（Browser Direct）照舊每次新的一批：它讀的是瀏覽器還在寫的資料庫，同一個路徑再匯入是較新的一份，不是同一份匯出；Chrome 只留 90 天，重來的代價小。
    - [x] 2. 接著做的代價要低，數字要對；`import_equivalence` 驗中斷後接著匯入跟一次跑完相同。重讀的前段都是重複，原本每筆仍把它的頁標成要重建搜尋文件、排進索引；現在只有新的網址列或帶來較新觀察的網址列才標（`UpsertedUrl.rewritten`）。14.4M 上把同樣 100 萬筆再匯入一次 219 → 62 s（每筆 62 µs，新紀錄約 500 µs；`ipc-performance.md` §12）。這一批之前寫過的造訪（`written_by`：同一來源造訪、同一批）不算新增、也不算「已在存檔裡」，結束時加上之前那次的新增與同一次造訪數。`import_equivalence`（`WORK-IMPORT-BULK-WRITES` 步驟 2）已驗中斷後重跑跟一次跑完的各表相同；`turso_write_path.rs` 驗接著做只有一批、數字是 (20,003, 20,003, 0)、完成後再匯入是新的一批全是重複，以及撤銷過的中斷匯入不被接著做。
    - [x] 3. 匯入卡說明是接著上次的；E2E：中斷一個匯入再匯入一次。匯入卡加一行「接著完成了 {日期} 中斷的這份匯出；上面的數字包括那次已經存下的」（三種語言）。`takeout-continue.spec`（restart 專案）在匯入存下第一個 chunk 後真的殺掉 app，重開再匯入：「25,000 筆新造訪」、「0 筆已在存檔裡」、那一行、只有一批且 25,000 筆可見。順帶修了 E2E 用的 dev IPC bridge：它只有一條執行緒，命令直接在上面跑，匯入跑完前其他請求與事件串流都在等（測試看不到匯入中的批次與進度）；現在每個命令跟桌面 app 一樣放到 blocking pool 跑（`dev_ipc_bridge/router.rs`）。重開後的頁要 reload，否則還是被殺掉那個 app 的畫面（`support/app.ts` 註明）；`wipe.spec` 把這份匯出的 25,000 筆算進要刪的造訪。
    - [x] 4. 文檔、CHANGELOG。（`features/archive.md`、`ipc-performance.md` §12。）重新匯入已在存檔裡的紀錄會把來源證據再寫一份（每次執行一個 source batch；讀的人按造訪合併，不會算兩次），接著做的匯入也一樣，另列 BACKLOG `WORK-EVIDENCE-REIMPORT`。

- [x] **WORK-HOME-ALERTS-FOLLOWUPS** — Home 警告列的兩個小缺口（2026-10-11 從 BACKLOG 搬上；2026-10-10 收工審查時找到）
  - 讀先：`docs/features/archive.md`（Home 的警告）、`docs/design/screens-and-nav.md`（Home）、`docs/design/ux-principles.md`、`src/features/home/alerts.ts`、`vault-core` 的排程器狀態（`overdue_issue`）。
  - 鑰匙圈整個不能用（例如沒有 secret service 的 Linux）又沒存密碼時，「只有你知道密碼」那列的「存到鑰匙圈」連到 Security，那裡的開關是停用的，走不通；「我有妥善保管」仍可用。要換成說得通的動作或文字。
  - 「自動備份已經停了」從最新一次嘗試起算三次檢查。筆電整晚睡著時，醒來到 launchd 補跑之前的幾十秒內打開 Home 會看到它；要在桌面上看一次，必要時從喚醒時間起算。
  - 步驟：
    - [x] 1. 鑰匙圈不能用時，「只有你知道密碼」那列換成走得通的動作或說法（三種語言）。2026-10-11：這台電腦沒有鑰匙圈時，那列不連到 Security，改寫「存檔已加密，這台電腦上也沒有能存密碼的鑰匙圈……請把它存在密碼管理器裡，或寫下來放在安全的地方」，「我有妥善保管」照舊。「鑰匙圈無法使用」那列（設定要存在鑰匙圈、鑰匙圈卻不在）同樣拿掉「打開安全性」：Security 裡只有停用的開關，PathKeep 裡沒有能修的地方。E2E 用的檔案鑰匙圈可以被測試設成不可用（目錄裡放 `unavailable`，只在 debug build），跟真的沒有時一樣讀不到、存不了。
    - [x] 2. 「自動備份已經停了」從喚醒時間起算，或在剛醒來時不報；寫下會怎麼錯再改，必要時在桌面上看一次。選「剛醒來時不報」：電腦醒來或開機後 15 分鐘內，「已經停了」與「中途停止」都不報（`schedule_attempts::caught_up`）；之後照舊從最後一次嘗試起算三次檢查，所以常睡的筆電上排程真的停了，醒來 15 分鐘後就會報。不從醒來起算三次檢查：每天備份的檢查間隔 6 小時，要連續醒著 18 小時才報，筆電上等於永遠不報。醒來時間：macOS `kern.waketime`／`kern.boottime`，Windows `CallNtPowerInformation(LastWakeTime)`（`vault_platform::awake_since`）；Linux 不回報已安裝的排程，用不到。讀不到就照常報，不當成剛醒。睡著前在跑的備份醒來後還在跑，不再被標成中斷；新的 worker 啟動時把前一次標成中斷的那條路不受影響，因為 launchd 與 Task Scheduler（`IgnoreNew`）都不會在舊的還活著時再起一個。驗證：`schedule_attempts.rs` 先寫下會怎麼錯再寫測試；macOS 在本機讀了這台的醒來時間，跟 `sysctl` 一致，但這台那之後沒睡過，睡一晚醒來的實際情形沒看到；`kern.waketime` 在 dark wake（Power Nap）是否也更新沒驗證（若會，launchd 在 dark wake 也會跑，帳本會有那次的嘗試）。Windows 只在 Modal 上對 msvc target 跑過 clippy，沒在 Windows 上執行。Linux 上排程永遠不是 installed，E2E 走不到這條路。
    - [x] 3. E2E（`home-alerts.spec`）、文檔、CHANGELOG。E2E 驗兩則鑰匙圈警告在沒有鑰匙圈時不連到 Security、Security 的開關停用、鑰匙圈回來後又出現「存到鑰匙圈」；文檔 `features/archive.md`、`screens-and-nav.md` Home。

- [x] **WORK-IMPORT-CANCEL** — 匯入中停不下來（2026-10-11 加入；讀碼時發現，已在程式碼確認）
  - 讀先：`docs/features/archive.md`（匯入、中斷的匯入接著做）、`takeout/import_flow.rs`、`takeout/browser_history.rs`、`src-tauri/src/worker_bridge/import.rs`、匯出的取消（`vault_core::cancel_export`，同一種登記方式）、`src/features/backup/import-card.tsx`、`browser-import-card.tsx`。
  - 現象：從介面開始的 Takeout 與瀏覽器檔案匯入走 `import_takeout_with_progress`，帶的是沒有人按得到的 `CancelToken::new()`；匯入中的卡片只有進度，「取消」只在預覽時有。要停只能關掉 app。14.4M 的一次性匯入約 1.7 小時。`WORK-TAKEOUT-RESUME` 讓停下的匯入能接著做，但停下本身還做不到。
  - 步驟：
    - [x] 1. 寫下會怎麼錯（停在一個 chunk 中間、停的同時剛好做完、停下後再匯入同一份接著做、瀏覽器檔案匯入、停下時別的寫入在排隊、停下後 app 關掉），再做後端：每個匯入有 id，取消命令照匯出的登記方式；停下後批次是 interrupted、已寫入的保留。2026-10-11：會怎麼錯另外找到三個：停在檔案中間時，那個檔案在審查裡被記成讀不了（「解析失敗」）；停下的匯入存下的造訪永遠進不了洞察（只有成功才排重算）；按了停止的 id 晚到，停到下一個匯入。做法：`takeout/import_jobs.rs` 照 id 登記每個匯入的 token，`stop_import(id)` 只停還在跑、還沒被要求停的那個，匯入結束就取消登記。停下不是錯誤：`import_takeout_with_control` 與瀏覽器檔案的版本回傳 `TakeoutInspection { stopped: true }`，數字從批次讀（每寫完一批都加進去；只看這次執行的統計，停在檔案中間時會少算），批次是 interrupted；停在檔案中間的那個檔案記成 `stopped` 與讀到的筆數，所以照常為它的來源排洞察重算。剛好寫完最後一批才停的照常完成。指令：`import_takeout` / `import_browser_history` 多一個選填的 `importId`（不放進 request：73 個建構處，且 id 屬於這次執行），新指令 `stop_import`。測試：`import_jobs` 的登記、`turso_write_path.rs` 驗 Takeout 停下的數字等於批次、檔案不是解析失敗、有來源可重算，以及瀏覽器檔案停下後再匯入是新的一批、存下的算已在存檔裡；原本期待取消是錯誤的三個測試改成新的契約。
    - [x] 2. 匯入卡匯入中有「停止」（三種語言）；停下後寫已存下幾筆、同一份再匯入會接著做。「停止」→「正在停止…」，停下寫「已停止。存下了 N 筆新的瀏覽記錄」；下一句照實說：Takeout「再匯入同一份匯出就能完成：會從頭再讀一遍，已經存下的很快略過」（原本寫「從停下的地方接著做」不對：沒有記位置，重匯從第一筆讀起，已存的每筆約 62 µs，進度從 0 數起），瀏覽器檔案「再匯入這個檔案會補上其餘的；已經存下的會算作已在存檔裡」。兩種匯入的狀態搬到 router 之上（`features/backup/import-runner.tsx`，掛在 `src/app/index.tsx`）：原本放在 Backup 頁，離開再回來卡片變回空白、匯入卻還在跑，也沒有停止（`archive.md` 早就要求切頁不丟進度）。
    - [x] 3. E2E：開始一個匯入、停止、再匯入同一份接著做完。`import-stop.spec`（自己一個 `stop` 專案，在 restart 之後：放進 restart 會照檔名排在語意索引之前，索引多了這些頁就逾時）：5 萬筆的 Takeout 匯出，存下第一批後離開 Backup 再回來仍在匯入，按停止，卡片的筆數等於批次的可見筆數、批次 interrupted，再匯入同一份是同一批、5 萬筆全在；5 萬筆的 Firefox 檔案停下後再匯入是新的一批，補上其餘的、存下的算已在存檔裡。`wipe.spec` 把兩份都算進去。匯入的結果現在離開 Backup 也留著，`browser-import.spec` 與 `takeout-import.spec` 再檢查一個檔案前先按「再匯入一個」，跟使用者一樣。一次 gate 裡 `security.spec` 的改密碼一次超過 60 秒（重跑 8.7 s 過），另列 BACKLOG `WORK-REKEY-STALL`。後續：使用者按停止的批次原本跟當掉留下的一樣標成 interrupted，一直排在「最近的匯入」最前面，瀏覽器檔案再匯入是新的一批、停下的那筆永遠不會變；改標 `stopped`，照時間排（Takeout 再匯入照樣接著做），當掉留下的 interrupted 仍排前面。`insights-time-zone.spec` 等時區重建完成時，「正在重新整理」的通知可能還沒出現就判定完成，讀到前一個時區的數字（讀到 100，應是 62）；改成等後端說每個設定檔的洞察都已在選的時區（`get_insights_time_zone`）。
    - [x] 4. 文檔、CHANGELOG。`features/archive.md`、`screens-and-nav.md` Backup、`desktop-command-surface.md`（`stop_import`、`importId`）。這個 block 起 gate 改在本機跑（Modal 超過用戶設的上限仍扣款，2026-10-11 停用；AGENTS.md 已改），本機以 `TZ=UTC` 跑，跟 CI 一樣：在 America/Phoenix 有 4 個既有測試只在 UTC 會過，另列 BACKLOG `WORK-TESTS-ANY-TIME-ZONE`。

- [x] **WORK-TESTS-ANY-TIME-ZONE** — 有些測試只在 UTC 的機器上會過（2026-10-11 從 BACKLOG 搬上：本機 gate 每次都靠它；同日改回本機跑 gate 時發現）
  - 讀先：`docs/architecture/insights-time-zone.md`、`docs/plan/program/quality-matrix.md`、`vault-core/src/utils.rs`（`local_day_range_ms`、`computer_time_zone`）。
  - 現象：CI 與之前的 Modal 都是 UTC。在這台 Mac（America/Phoenix）上 `bun run check` 有 4 個 vault-core 測試失敗：`ai::code_mode::tests::query_history_rows_carry_local_time_fields`（用電腦時區的中午建造訪，卻用釘死的 UTC 顯示，19:00 ≠ 12:00）、`search::ported_queries::history_keyword_query_supports_google_like_local_operators`（造訪在 1970-01-01 UTC 午夜後幾秒，`after:`/`before:` 照電腦時區的日子算，那是前一天）、`intelligence::compare_sets::tests::sets_found_while_streaming_are_read_back_newest_first`、`intelligence::tests::stage_rebuild::explain_entity_and_provider_snapshots_build_from_core_intelligence_tables`（後兩個還沒看原因）。產品本身一致：AI 工具、搜尋的日期條件與顯示都用電腦時區；是測試假設了 UTC。2026-07-26 在這台跑過全綠，所以是那之後加的測試或改動。暫時在本機以 `TZ=UTC` 跑 gate，跟 CI 一樣。
  - 方向：每個測試要嘛釘住自己用的時區（夾具、條件、顯示用同一個），要嘛照電腦時區算期望值；gate 另在一個非 UTC、跨日界的時區（例如 Pacific/Kiritimati 或 America/Phoenix）跑一次 Rust 測試，擋住新的。
  - 步驟：
    - [x] 1. 每個失敗的測試寫下它假設了什麼（後兩個先查出原因），改成釘住自己用的時區，或照電腦時區算期望值；不改產品的時區行為（AI 工具、搜尋、洞察都照電腦或洞察的時區，已一致）。2026-10-11：`code_mode` 的日期測試用電腦時區顯示（跟 app 一樣，日期條件也是電腦時區）；搜尋的 `after:`/`before:` 用那筆造訪在電腦時區的那一天；`compare_sets` 的 generation 記下 UTC（洞察照資料建的時區讀範圍，沒記就用電腦時區）；`stage_rebuild` 釘 `insights_time_zone` 為 UTC，「往年今天」也照 UTC 算今天（原本用電腦時區，`Pacific/Kiritimati` 才露出來），2 月 29 日往回找到有這天的年份。
    - [x] 2. gate 在一個非 UTC、日界跟 UTC 差很多的時區再跑一次 Rust 測試，擋住新的；本機 gate 不再需要 `TZ=UTC`。不另跑一次：`test:rust` 與 `test:desktop-bridge:rust` 固定在 `Pacific/Kiritimati`（UTC+14、沒有夏令時間），每台電腦都一樣；E2E 的 app 與瀏覽器固定在 UTC（`scripts/run-playwright.mjs`），spec 本來就照 UTC 數日子。驗證：全部 Rust 測試在 Kiritimati 與 America/Phoenix 都過（`--no-fail-fast`）；完整的 `bun run check` 在這台 Mac 上不加任何時區設定全過。
    - [x] 3. 文檔（`quality-matrix.md`）、CHANGELOG。`quality-matrix.md` 寫下兩個固定的時區與測試的規矩，順便補上現在的 E2E 專案順序。

- [x] **WORK-SITE-CATEGORY-REVIEW** — 讓用戶看見並改網站分類（2026-10-11 從 BACKLOG 搬上；2026-10-08 從 `WORK-INSIGHTS-RESTORE-2026-10` 拆出）
  - 讀先：`docs/features/deterministic-intelligence.md` §5.2、§6.3；`vault-core/src/intelligence/site_dictionary/overrides.rs`；`docs/design/screens-and-nav.md` §Insights。
  - 起因：§6.3 要求 unknown 比例與最常去的未分類網站可 review、用戶 override 永遠優先。後端已有 override 表（`upsert_site_dictionary_override`），但沒有命令也沒有畫面，v0.3 也沒有。「哪類網站」卡只能寫出未分類的比例。
  - 前提：`WORK-INSIGHTS-RESTORE-2026-10` 的 ⑥「重新分類」，否則改一個網站就整個重建（14.4M 約 97 分鐘）。
  - ⑥ 已做（只重新分類分類真的變了的造訪），但仍把全部頁面各分類一次（14.4M 約 3.19M 頁、67 s）；只改用戶 override 時，要只重分 override 指到的網站的頁（2026-10-10 從 Insights 14 搬來）。
  - 目標：site 頁可改網站分類（寫 override、只重新分類受影響的造訪）；「哪類網站」卡的「未分類」列連到最常去的未分類網站。改分類要很快反映在 Insights。
  - E2E：改一個未分類 fixture 網站的分類，重建後卡上該類的占比照手算增加。
  - 步驟：
    - [x] 1. 寫下會怎麼錯（改了分類卻要整個重建、只改一個網站卻重分全部頁面、override 被規則蓋掉、未分類比例與連結對不上、各設定檔與「所有瀏覽器」），再做後端：讀寫 override 的命令；只重新分類 override 指到的網站的頁。2026-10-11：另外找到的：override 原本要三樣（網站類別、頁面種類、interaction）都有才算，只改網站類別會被丟掉，而三樣都給又會讓 GitHub 的 issue 不再是 issue——改成只要網站類別，頁面種類照規則（`visit_taxonomy::classification`）；建置中又改了另一個網站時，原本 pending 的建置會整個重建，現在接著做，同一個工作建完再跑一輪；跑著的工作被要求重算時只記一筆不再排隊，所以那一輪由工作自己跑；打開 app 時要補的建置原本強制 full（改一個網站類別就整個重建 14.4M），改成由建置決定。做法：每次建置記下當時的 override（`category_overrides`），下一次比對，只有整個網站的類別變了就只走那些網站的頁（頁照 `idx_pages_registrable_domain` 依序、再用 `idx_urls_page_id` 找這個設定檔的網址）。命令 `set_site_category`、`get_sites_in_category`；site 的 deep dive 多 `userCategory`、`listCategory`。用戶決定（2026-10-11）：整個網站的類別不蓋過清單另外分類的部分（`google.com` 裡的 Gmail、Google 文件，`ycombinator.com` 裡的 Hacker News），這些主機與底下的主機照清單；同一個名稱上仍是使用者的先（`deterministic-intelligence.md` §5.2、§6.3 照改）。site 的 deep dive 多 `listedParts`（清單另外分類、存檔裡有頁面的部分：每個部分查一次網址索引）與 `categoryPending`（建置記下已發布的洞察是用哪些類別建的〔`published_categories`〕，跟現在的不同就是還在更新）。測試：`visit_taxonomy` 只改網站類別時頁面種類不變、網站的其他主機跟著、清單另外分類的部分（exact rule 與路徑規則的主機）照清單、使用者指定主機時照使用者、列出的部分不含另一個網站、清單沒有的網站也行；`reclassify.rs` 只重分那個網站、拿掉 override 回到規則、建置中又改另一個網站，三種都跟從頭建的一樣，網站頁的「更新中」在發布前為真、發布後為假、沒改的網站一直為假。
    - [x] 2. site 頁可以改網站分類（三語）；「哪類網站」卡的「未分類」列連到最常去的未分類網站。在 14.4M 上量改一個網站要多久反映到 Insights。site 頁右上「網站類別」：「PathKeep 清單：某類」或選的類別，改了到洞察照新類別建好前寫「正在更新洞察…」（變更等到網站資料重讀完才算完，中間不會閃回舊的）。原本前端拿網站的建置類別（整站多數造訪的類別）比清單給首頁的類別，用路徑規則分類的網站（`mio-rs.github.io` 的文件頁）就永遠寫「正在更新洞察…」、每 2 秒重拉；改由後端回報。同一次找到：site 與 page drill-in 換到另一個網站或頁面時，先顯示上一個的數字（`mio-rs.github.io` 頁上顯示 `rust-lang.github.io` 的 559 次瀏覽），改成只有同一個網站換範圍時保留。清單另外分類的部分在選單旁寫「N 個部分另外分類」，點開列出。「未分類」那列是按鈕，打開「不在清單上的網站」，瀏覽最多的在前、可再顯示更多，點一個到它的網站頁。14.4M 沒量：這台 Mac 放不下 14.4M 的測試存檔（約 40 GB，剩 16 GB），用戶指示先把任務做完再一起實測，列在 BACKLOG `WORK-SCALE-BENCH-RERUN`；成本照那個網站的網址數與日子數，不再照整個存檔。
    - [x] 3. E2E：改一個未分類 fixture 網站的分類，重建後卡上該類的占比照手算增加。`site-category.spec`（change 專案）：從「未分類」列打開清單找到瀏覽最多、全部未分類的 fixture 網站，到它的頁選「新聞」，等後端的類別數變好：新聞＝那個網站的造訪數（照 fixture 手算），未分類少同樣多，卡上「新聞」的占比照算，清單裡不再有它；選回「PathKeep 清單」後各類數字跟原本一樣。手算的網站類別抽到 `support/site-kinds.ts`，`insights.spec` 共用。第二個測試：`ycombinator.com` 頁列出「1 個部分另外分類」（`news.ycombinator.com`、論壇），選「新聞」後等後端說洞察照新設定建好，各類的數字都不變（fixture 在這個網站的造訪都在 Hacker News）；沒人改過、頁面由路徑規則分類的網站不寫「正在更新洞察…」。
    - [x] 4. 文檔、CHANGELOG。`deterministic-intelligence.md` §5.2、§6.3、`screens-and-nav.md`（site、哪類網站）、`store-schema.md`（建置記下 override、只走改了的網站、已發布的類別）、`desktop-command-surface.md`（兩個命令）。

- [x] **WORK-EVIDENCE-REIMPORT** — 重新匯入已在存檔裡的紀錄，把它們的來源證據再寫一份（2026-10-11 `WORK-TAKEOUT-RESUME` 收工時找到；2026-10-12 從 BACKLOG 搬上）
  - 讀先：`docs/architecture/data-model.md`（source evidence）、`archive/source_evidence.rs`、`archive/ingest/consumer.rs`、`intelligence/phase_three.rs`（讀證據的地方）。
  - 現象：證據列（`visit_search_evidence`、`visit_navigation_evidence`、`visit_engagement_evidence`、`visit_context_evidence`、`native_entities`）掛在每次執行的 source batch 下，沒有內容鍵。同一份檔案再匯入一次（包括接著做中斷的匯入）時，已在存檔裡的造訪的證據再寫一份。讀的地方按造訪合併，數字不會錯，但佔空間、拖慢匯入。
  - 方向：先在 14.4M 上量重新匯入多寫了多少列、多少空間與時間；再決定重複造訪的證據怎麼處理（同一來源的不再寫，另一個來源帶來的新欄位照寫），先寫下會怎麼錯。
  - 2026-10-12 讀代碼時另外找到：讀的地方（`phase_three::load_engagement_evidence`、`load_context_evidence`）同一次造訪同一個 key 有多行時，靠強制的 `(profile, visit)` 索引照 rowid 排，最新寫的碰巧贏；沒有寫明，換個查詢計畫就可能拿到舊值（造訪的停留時間在兩次備份之間會變，Chrome 在分頁關掉時才寫）。
  - 14.4M 的絕對數字留給 `WORK-SCALE-BENCH-RERUN`（用戶 2026-10-11：先做完任務再一起量；雲端環境只能寫約 40 GB，放不下）。多寫的列數與重複的造訪數成正比，在小存檔上量出比例。
  - 步驟：
    - [x] 1. 寫下會怎麼錯：同一份檔案再匯入（含接著做中斷的匯入、備份重掃改過的網址）把相同證據再寫一份；值變了的證據（停留時間、網址的造訪次數）被當成重複丟掉；讀的地方拿到舊值；兩個來源設定檔的相同內容被當成同一份；舊格式存檔轉換後仍有重複、轉換中斷後重跑出錯或刪錯；唯一索引讓匯入在 14.4M 上變慢或存檔變大。再做：每張證據表一個內容鍵（來源設定檔 + 內容欄位，不含 batch 與寫入時間）的唯一索引，相同內容不再寫；讀的地方同一 key 取最新寫入的；沒人讀的 batch 索引換掉；轉換舊存檔時去重一次（可續做）。做法：`archive::source_evidence::FAMILIES` 定義每張表的內容欄位（原生實體不含 metadata：同一份 Takeout 從別的資料夾讀是同一份證據）；寫入 `ON CONFLICT(content_key) DO NOTHING`，`coverage_stats_json` 多記 `evidenceRowsWritten`；讀的地方 `ORDER BY e.id`；轉換在證據表複製並驗證後跑 `conversion::dedupe_source_evidence`，狀態記下已驗證，續做時不再拿縮小的表去對舊檔。
    - [x] 2. 測試：同一份瀏覽器檔案匯入兩次與接著做中斷的匯入，證據列數不變；停留時間變了的造訪再匯入，讀到新值；轉換有重複證據的舊存檔，重複的去掉、轉換可中斷後續做。`source_evidence_tests`（再讀到不寫、值變了與另一個設定檔各是一行、換路徑的原生實體是同一份、舊格式去重後鍵與寫入端一致且可重跑）、`phase_three` 讀最新值、Safari 再匯入（原本把證據翻倍寫成預期）、轉換在去重後被停再續做（拿掉修正時以 `conversion-digest-mismatch` 失敗）。沒加 E2E：畫面上沒有它的行為，量得到的只有檔案大小與時間，見步驟 3。
    - [x] 3. 在小存檔上量：重新匯入前後的證據列數、檔案大小與匯入時間，改前改後各一次。`reimport_evidence_bench`（20 萬筆造訪、debug build）：改前再匯入多寫 62 萬列、173.6 → 347.4 MB、71 s；改後 0 列、大小不變、49 s；第一次匯入不變（`ipc-performance.md` §15）。14.4M 的時間仍歸 `WORK-SCALE-BENCH-RERUN`。
    - [x] 4. 文檔（`data-model.md`、`store-schema.md`）、CHANGELOG。

- [!] **WORK-REKEY-STALL** — 改密碼偶爾超過一分鐘才回來（2026-10-11 本機 gate 看到一次；2026-10-12 等重現：取樣已接上，雲端 6 次沒重現）
  - 讀先：`vault-worker/src/app.rs`（`rekey_archive_database`）、`vault-core/src/maintenance/mod.rs`（`rewrap_password`：`ArchiveOpGate`、`ENVELOPE_ACCESS`）、`src-tauri/src/dev_ipc_bridge/router.rs`。
  - 現象：`security.spec`「changing the archive password needs the current one」等「Password changed.」60 秒沒等到；trace 裡 `rekey_archive` 沒有回應，同時 `app_snapshot`、`get_maintenance_progress` 照常幾毫秒回來。幾分鐘後取樣，app 裡已經沒有卡在改密碼的執行緒（最後做完了）；重跑這個測試 8.7 s 過了。改密碼本身是三次 Argon2（各約 0.36 s）加寫一個檔，正常約 1 秒。
  - 為什麼要查：dev IPC bridge 從 `WORK-TAKEOUT-RESUME` 起跟桌面 app 一樣讓命令同時跑，之前一次只跑一個，可能把這類互相等的情形藏起來了；桌面 app 本來就是同時跑。
  - 方向：在改密碼卡住時取樣（E2E 失敗時自動對 app 跑 `sample`），找出它在等什麼，再修；寫下會怎麼錯（改密碼時有備份、匯入、洞察重算或另一個維護在跑）。
  - 步驟：
    - [x] 1. E2E 失敗時自動取樣：`tests/e2e/support/thread-stacks-reporter.ts`，測試失敗或逾時的當下對 app 與 worker 的每條執行緒取堆疊（Linux `gdb`、macOS `sample`），存到 `artifacts/e2e/thread-stacks/`（2026-10-12；用一次逾時的 first-run 驗過，44 條執行緒、有函式名）。
    - [ ] 2. 重現並找出在等什麼。2026-10-12 雲端（Linux、4 核）把 change 專案連跑 6 次，改密碼都在幾秒內完成，沒重現。讀代碼：dev bridge 每個命令在 tokio 的 blocking 池上（上限 512，不會排隊）；`rewrap_password` 等的兩把鎖，`ArchiveOpGate` 只有使用者自己按的維護（還原、清空、保留、快照、遷移、轉換）會拿，`ENVELOPE_ACCESS` 只有開存檔時拿；`security.spec` 那段都沒在跑。還沒排除的：Mac 上 gate 同時編譯時的記憶體壓力（三次 256 MiB 的 Argon2 被換頁）。下次 gate 再出現，`thread-stacks/` 會留下改密碼當下在做什麼。
    - [ ] 3. 修、寫下會怎麼錯（改密碼時有備份、匯入、洞察重算或另一個維護在跑），文檔、CHANGELOG。

- [x] **WORK-RUN-LIFECYCLE-GUARDS** — P1 follow-up from 2026-07-23 silent-failure audit（2026-10-12 從 BACKLOG 搬上）
  - 讀先：`docs/architecture/decisions/003-run-model.md`；`docs/plan/program/quality-matrix.md`；`archive/maintenance.rs` retention/snapshot restore；Takeout / Browser Direct import run creation/finalization；Audit read models。
  - 目標：建立 reusable run-attempt finalizer/guard，讓 canonical run row 一旦建立，任何 transaction 前置、commit 後 follow-up、manifest/stats/batch finalization 錯誤都留下 terminal、帶原始錯誤與 partial-commit phase 的結果，不再永久 `running`。
  - 已確認範圍：retention prune；checkpoint snapshot restore；Takeout import；Browser Direct import；backup commit 後 manifest/search-projection/finalize tails。另修 Audit「Last 30 days」實際只取 12 筆、paper chain 再截 6 筆的 truth mismatch，以及 native worker stdout/stderr bounded rotation。
  - 契約：每條舊碼 failure window 都先有 failing regression；若資料 transaction 已 commit，狀態必須誠實區分 committed-with-followup-failure，不得假裝完全失敗或成功；finalizer 自身錯誤不得覆蓋原始錯誤。
  - 2026-10-12 照現在的代碼重新盤點（Turso 遷移後檔名都換了）。`runs` 的建立與收尾在 `archive/write_runs.rs`（`start`／`complete`／`stopped`／`finish_in`）、`ai/native_ledger.rs`、`takeout/import_run.rs`（匯入的 guard）、`conversion.rs`（同一造訪連結）；開存檔時把 `running` 改成 `interrupted` 的恢復在 `vault.rs`，只涵蓋 backup、import、snapshot_restore、rollback、restore。
  - 步驟：
    - [x] 1. 寫下會怎麼錯，每條先有會失敗的測試：
      - 被打斷的 run 永遠是 `running`：保留清理、Doctor、同一造訪連結（轉換被殺掉後續做時另開一筆，舊的一起帶進新存檔）、AI 索引、助理，開存檔時的恢復不認得這些種類。
      - 已經 `success` 的 run 被改寫成 `failed`：`finish_in` 不看原本的狀態；保留清理先記成功、再寫 manifest，manifest 失敗就被 `stopped` 蓋成失敗，檔案卻已經刪了。
      - 資料已經寫進去，收尾步驟（審計檔、預覽、manifest、AI 索引的 ledger）失敗時命令回錯：匯入另外把每個認得的檔案標成「解析失敗」，批次明明已經匯入。要改成 run 仍是成功、`warnings_json` 記下哪一步沒做成與原始錯誤，命令照常回結果。
      - 收尾本身失敗：Doctor 的 `complete` 失敗就直接回錯、沒收尾；還原失敗時先讀 `stats_json` 才收尾，讀失敗就沒收尾；AI 索引在受保護的區塊外寫 ledger 的開始。
      - 收尾的錯蓋掉原始錯誤。
    - [x] 2. 修：`finish_in` 只從 `running` 轉出；成功之後的收尾失敗記成 run 的警告（共用一個 helper）；恢復涵蓋所有種類；上面各個窗口。`write_runs::after_success`（警告碼 `review-record-failed`，三語）用在兩種匯入、撤銷／還原匯入、保留清理的 manifest、存檔還原與加密變更的 manifest；`end_failed`／`end_failed_ai_run` 取代 `stopped(...)?`；AI 索引先寫 ledger 再記成功，ledger 的開始失敗也收尾；讀批次時補寫審計檔失敗不再讓整個批次打不開（`preview_import_batch`）。測試：`write_runs_tests`、`vault::tests` 的每種 run、匯入審計目錄唯讀時仍匯入並記警告、保留清理的 manifest 目錄唯讀時仍成功並記警告。同一造訪連結沒另加 guard：轉換被打斷時舊的那筆在新存檔第一次開啟時就被標成 interrupted。
    - [x] 3. 「最近的執行」：卡片拿 12 筆（`RECENT_RUNS_SQL`），每次 MCP 查詢、助理、AI 索引都是一筆 run，會把備份擠出去；卡片不認得 rollback、restore、same-visit、ai_index、assistant、mcp_query，都用備份的寫法。舊項目說的「Last 30 days 只取 12、再截 6」在新前端已不存在。做法：`RECENT_RUNS_SQL` 不列 AI 的 run（表裡照留）；卡片認得 rollback、restore、same-visit（三語，跟匯入卡片的「復原／還原匯入」同詞），撤銷的 `newVisits` 是藏起來的筆數，不再寫成「新增」。AI 的 run 該在哪裡給人看（尤其 MCP 查詢的審計）另列 BACKLOG `WORK-AI-RUNS-AUDIT-VIEW`。
    - [x] 4. 日誌有上限：`logs/owner-startup.log`（背景 app 的 stderr，一直附加）與 macOS launchd 的 `worker.stdout.log`／`worker.stderr.log`（每次排程都附加）沒有輪替。`vault_owner_ipc::cap_log`：超過 4 MB 就複製成 `.1`（取代前一份）再清空，launchd 開著的檔案照樣往下寫；背景 app 每次啟動前、排程的 `--due-only` 每次開始時各做一次。
    - [x] 5. 文檔（ADR-003 補「終止狀態不再改寫、收尾失敗是警告」、`data-model.md`）、CHANGELOG。

- [x] **WORK-CI-FIXTURE-DAY-ZONE** — PR 的 CI 有一個 E2E 失敗，本機 gate 又找到一個（2026-10-12）
  - 讀先：`scripts/fixtures/synthetic-browsers.mjs`、`tests/e2e/home.spec.ts`、`tests/e2e/insights-time-zone.spec.ts`、`docs/architecture/insights-time-zone.md`。
  - [x] 1. `home.spec`「同一個搜尋的改寫是一組」在 CI 失敗：合成資料同一天的瀏覽時段會重疊，另一個主題的搜尋剛好落在「台北天氣 v2」與「台北天氣 v2 eg」之間，trail 斷了，「台北天氣 v2 eg」跟這組的第一次搜尋「台北天氣預報」只共用 3／7 個詞，自成一組。合成資料的時段改成照開始時間排、前一段結束才開始下一段（一個人一次一段）。用 400 個不同的 `now`、三個時區驗：改前 67,131 組改寫有 76 組被打斷，改後 0。
  - [x] 2. 本機 gate 的 `insights-time-zone.spec` 換回 UTC 後，那一天顯示 Taipei 的數字：洞察「某一天」的讀取（當天、當天的時段與搜尋、時段明細）的快取 key 沒有時區，其他範圍讀取有（`scopeKey`）。看過的那天在換時區重建後仍顯示舊時區的數字。key 加上洞察的時區。
  - [x] 3. 完整 gate（本機 75 個 E2E 全過）、推上去讓 PR 的 CI 重跑；CHANGELOG。

- [x] **WORK-AI-SERVICES-2026-10** — AI 服務設定（用戶 2026-10-12）
  - 讀先：`docs/features/intelligence.md`（AI、Provider requirements、invalidation）、`docs/architecture/ai-security-posture.md`、`docs/architecture/desktop-command-surface.md`。
  - [x] 1. App 內建模型說清楚：Settings 寫出模型（`minishlab/potion-multilingual-128M`，model2vec，256 維）與大小。換模型就要重建：索引已按「服務 + 模型」分開存、搜尋會說設定變了，但在設定裡改外部服務的模型或網址不會排重建（新模型的索引是空的），舊模型的向量檔也從不刪。改成：改模型或網址時先告訴使用者要重建幾頁（PME），確認後排重建、刪舊的向量檔。內建模型的檔案驗證寫死預設模型的雜湊，換別的 repo 一定失敗：要嘛照 repo 存驗證清單，要嘛說明只有這一個（決定記在文檔）。2026-10-12：Settings 在內建模型下寫「potion-multilingual-128M，256 維，隨 PathKeep 提供…換成別的模型會重新建立索引」；內建的只有這一個（`intelligence.md` §5 記下）。編輯 embedding 服務換模型時，對話框在存檔前說要重建幾頁、舊的索引會刪，語意搜尋開著就「儲存並重建」、關著寫「開啟時」；存了就照新模型建。舊索引由建索引的背景工作在開始時刪：設定裡沒有的每個「服務 + 模型」（`forget_unconfigured_indexes`，資料列分批刪、檔案與 totals 一起），測試 `an_index_made_with_a_model_no_longer_set_up_is_deleted_and_the_current_one_kept`。改網址不重建：索引照「服務 + 模型」，網址換了但模型一樣時，建置的指紋比對（`configDrift`）照舊會發現設定變了。
  - [x] 2. LM Studio embedding：請求格式沒錯（2026-10-12 在本機 LM Studio 用 nomic 實測 200、768 維）。錯的是錯誤被藏起來：LM Studio 對錯的路徑回 HTTP 200 + `{"error": …}`，我們只看狀態碼，使用者只看到「parsing embeddings response body」。修：2xx 但 body 有 `error` 算失敗、顯示原文；解析失敗附 body 開頭；LM Studio、Ollama 的網址自動補 `/v1`、去掉多餘的 `/embeddings`；分出「網址不對」「不是 embedding 模型」兩種錯誤（三語、附修法）。Ollama 聊天的預設網址缺 `/v1`，一起修。2026-10-12：`openai_api_root`（embedding、聊天、連線測試都用），`service_error`、`reply_excerpt`，錯誤碼 `bad-endpoint`（三語）；「不是 embedding 模型」沒另分一碼：服務的原話照樣顯示，清單也只列 embedding 模型。Ollama 預設網址改成帶 `/v1`。
  - [x] 3. 讀出服務有哪些模型：LM Studio `GET /api/v0/models`（有 `type`：llm / embeddings，與 `max_context_length`）、Ollama `GET /api/tags` + `POST /api/show`、其他 OpenAI 相容 `GET /v1/models`。新命令 `list_ai_provider_models`；設定裡的模型欄改成可選的清單（照用途過濾，聊天只列 LLM、embedding 只列 embedding），仍可手打；結果存進 `modelCatalog`。2026-10-12：`ai/model_list.rs`（五種格式），表單的模型欄是輸入框加「瀏覽清單」，下面一行說讀到幾個、讀不到的原因；`modelCatalog` 沒改：它只在存檔時記下選的那個，清單每次打開表單時重讀，不存。
  - [x] 4. E2E：本機假的 OpenAI 相容服務（已有的 fake embedding server 擴充）回模型清單、對錯路徑回 200 + error：設定裡選得到模型、錯誤照原文顯示、改模型會先問要不要重建並真的重建。2026-10-12：`ai-services.spec`（change 專案）：假服務照 LM Studio 回答（模型清單、不服務的路徑回 200 + error）；用 LM Studio 視窗上的位址（沒有 `/v1`）新增，清單只列兩個 embedding 模型、標出已載入與 context，選的那個連線成功；改成伺服器上不是 API 的位址，失敗訊息照 `bad-endpoint` 說；換模型前寫出要重建的頁數（照 `estimate_reembed`）。真的重建與刪舊索引由 Rust 測試與 `semantic-index.spec` 的建置證明，這個 spec 不再建一次完整索引。
  - [x] 5. 文檔、CHANGELOG。`intelligence.md` §5、`desktop-command-surface.md`。

- [x] **WORK-TEST-CUT-2026-10** — unit test 只留最重要的（用戶 2026-10-12）
  - 讀先：`docs/plan/program/quality-matrix.md`、`docs/plan/test-audit-2026-10/README.md`、AGENTS.md「測試是契約」。
  - 起因：用戶：AI 寫的 unit test 多半只是 pin 住錯誤的行為，對找 bug 幫助不大、開銷很大，還會變成錯誤行為的理由；只留最重要的，regression 與正確性靠 E2E。上一輪（`WORK-TEST-AUDIT-2026-10`）只刪了 pin 錯誤、pin 實作、mutation 遺留，「該留」的標準偏寬，Rust 還有約 2,400 個測試，vault-core 一個 crate 跑 291 s。
  - 標準：留下的要同時是 (1) 壞了會傷資料、安全或默默給錯結果，(2) E2E 合理地碰不到（崩潰注入、競爭、惡意輸入、14.4M 規模、平台怪癖），(3) 說的是 spec、ADR 或真實事故的行為，不是「程式現在這樣寫」。另外留：安全與同意的關卡；14.4M 的查詢計畫與效能守衛（用戶 2026-10-12：「拿不住的話，留下來也沒事」）；已定案文檔要求的分類規則 fixture（`deterministic-intelligence.md` §6.3、§11）。
  - 分類（2026-10-12，只讀、逐條）：AI 570 → 55、存檔與資料安全 612 → 101、洞察與搜尋 554 → 67、其他 crate 與桌面殼 663 → 191、Vitest 8 → 2，再加回效能守衛與安全關卡。
  - [x] 1. 刪測試，連同只為它們存在的 production 程式碼（`cfg(coverage)` 雙胞胎、只給測試的 pub fn、沒有畫面呼叫的命令）；留下的三個 `demonstrates_bN` 測試改名；兩個用時鐘當種子的崩潰測試改固定種子。2026-10-12：`#[test]` 2,474 → 597（含保留的效能守衛、安全關卡、崩潰測試的子程序入口與 `#[ignore]` 量測），約 7 萬行；種子其實已固定（`VAULT_CRYPTO_SEED` 可換）。一起刪的 production 程式碼：所有 `cfg(coverage)`、只給測試的 fault seam（`fault_inject` 只留 `panic_at` 與 `exit_process_at_next_checkpoint`、`durable_io` 只留 fsync 注入）、測試專用的 batch builder 與 enqueue 路徑、`narrative.rs`、四個 `*_plane_bytes`、`validate_app_lock_config`、沒有畫面呼叫的命令（`security_status`、`prefetch_og_images`、`get_browse_day_insights`、`export_conversation_file`、排隊的 assistant 路徑）、每次建索引都整表掃一次的 `collect_stale_history_ids`（唯一的使用者是空的 sidecar 同步）。
  - [x] 2. `vault-platform/tests/native_host.rs` 不進每次的 gate（它在這台電腦上建真的鑰匙圈項目與 launchd agent），只在 `check:platform` 跑。
  - [x] 3. 刪掉的測試裡，E2E 碰得到但還沒有 spec 的（約 21 個：Ask 的接續提問與刪對話、Ask 用 oldest 跨年找第一次、刪標籤留筆記、只差追蹤參數的網址的星號、各設定檔的新網站、範圍內的常搜尋、時段分布、復原匯入後洞察清掉、已索引的頁再造訪只對應不重新 embed、改名的頁用新標題找得到、Ask 的步數上限……），同一個改動補成 E2E。2026-10-13：新的 `ask-chats.spec`（接續提問存在同一段對話、刪對話連引用的頁一起刪、重開的對話跟當下一樣、一直呼叫工具的模型在步數上限停下仍回答）、`insights-counts.spec`（常搜尋不分大小寫算一個、打的網址不算搜尋；新網站分設定檔與全部；時段分布 168 格逐格對 fixture）、`insights-reopen.spec`（清掉的洞察在下次打開 app 時重建）；`history-tools.spec` 加刪最後一個標籤留筆記、標籤不分大小寫與 `-tag:`、每個搜尋運算子的頁數與造訪數、瀏覽器與日期篩選決定一列算幾次造訪與顯示哪個時間、只差追蹤參數的網址共用一顆星與筆記、繁簡與全形；`browser-import.spec` 加撤銷匯入後洞察與星號；`backup.spec` 加洞察開著時備份進來的造訪；`semantic-index.spec` 加備份後索引自己跟上：照舊的頁不再送去 embed、改了標題的頁重新送、用新標題找得到。要逐格對數字的 spec 用 fixture 的 `FIXTURE_SCENES`。寫的時候找到四個產品問題：撤銷 / 恢復匯入不重建洞察、多個設定檔的刷新做完第一個就把洞察標成最新（兩個都修了，見 CHANGELOG）；「最舊」排序照最近一次造訪排（`WORK-SEARCH-FIRST-VISIT`，那條 E2E 先 `test.fixme`）；常搜尋顯示小寫而不是使用者打的字（`WORK-INSIGHTS-SEARCH-SPELLING`）。另見一次既有的筆記測試失敗，列 BACKLOG `WORK-NOTE-SAVE-FLAKE`。
  - [x] 4. 量 gate 時間（前後對照），文檔（`quality-matrix.md` 的「什麼時候才寫 unit test」換例子、測試清單；`test-audit-2026-10/README.md` 指向這一輪）、CHANGELOG。整個 `bun run check` 19.2 分鐘（之前 25.8；這次沿用編譯快取，乾淨建置另計），其中 E2E 93 條 10.3 分鐘；vault-core 一個 crate 291 → 153 s，最慢的一條是 50,021 頁的索引覆蓋（加密存檔、每批 1,000 頁，115 s，頁數少於 5 萬就驗不到上限）。

- [x] **WORK-SEARCH-FIRST-VISIT** — 「最舊」排序找不到第一次造訪（2026-10-12，`ask-chats.spec` 找到）
  - 讀先：`docs/features/recall.md`（排序）、`docs/architecture/search.md`、`vault-search/src/collector.rs`、`vault-core/src/search/{session,documents,regex}.rs`。
  - 現象：Ask 問「我第一次看 smol 是什麼時候」，模型用 `sort: "oldest"` 搜，回來的 5 頁都是最近兩週的；fixture 裡最早一次是三年前。搜尋索引一頁一筆，「最舊」比的是每頁**最近一次**造訪（`newest_visit_ms`），每列也顯示最近一次；一頁跨好幾年被造訪時，永遠排不到、也看不到它的第一次。History 的「最舊」走同一個 collector，應該一樣。舊的 unit test 每頁只造一次造訪，所以抓不到；這就是當年 Ask 說「第一次是 6 月 18 日」的事故。
  - 方向（原寫：存檔與索引各加一個「第一次造訪」欄位）：不用。搜尋階段每頁的時間本來就不是索引的 `newest_visit_ms`，而是從存檔裡範圍內的造訪現算的（`eligibility::Membership`，session 收集前覆蓋）；只要那裡也記下每頁第一次造訪就好。所以沒有改 schema、索引不重建、使用者的資料不用手動補。
  - 做了：「最舊」照每頁在範圍內的第一次造訪排，那一列顯示那次造訪（`hydrate`）；第一次造訪只在最舊排序時記（14.4M 時多一個約 290 萬格的陣列，其他排序不用）。regex 路徑一樣：候選頁取 `MIN`，沒有字面片段時從最舊往新走（`visit_time_ms>=?` seek，查詢計畫測試兩個方向都驗）。`vault_search::Hit` 的 `newest_visit_ms` 改名 `visit_ms`（排序依據的那次造訪），索引欄位不變。`ported_grouped` 原本把最舊排序下顯示最新一次當成對的，改成第一次。
  - E2E：`ask-chats.spec` 的「when did I first」打開：第一筆是 fixture 裡最早的那次，前三筆是最早被造訪的三頁，時間由舊到新。History 畫面沒有「最舊」排序（只有相關度與最新），所以不加 History 的；用最舊排序的是 Ask 與 MCP。

- [x] **WORK-INSIGHTS-SEARCH-SPELLING** — 「常搜尋」顯示的不是使用者打的字（2026-10-13，`insights-counts.spec` 找到）
  - 讀先：`docs/features/intelligence.md`（常搜尋）、`docs/features/deterministic-intelligence.md`。
  - 現象：前端（`insights/queries.ts` 的 `useFrequentSearches`）說常搜尋「照使用者最後一次打的樣子」顯示，但 `site_dictionary/classification.rs` 的 `normalize_query` 在存進造訪事實前就轉小寫，`search_events_rows.raw_query` 永遠是小寫，`FREQUENT_SEARCHES_SQL` 挑「最新的原文」挑到的也是小寫。fixture 最新一次打的是「SQLite WAL Mode」，畫面寫「sqlite wal mode」。分組（不分大小寫算同一個）是對的。
  - 方向：造訪事實存使用者打的字（只合併空白），`normalized_query` 照舊由它算；檢查每個讀 `search_query` 的地方是拿它比對還是顯示。洞察的規則版本要升，既有存檔打開時自動重建。
  - 做了（2026-10-13）：小寫其實有兩個源頭：存檔的 `search_terms.normalized_term` 本來就是小寫（Chrome 存的就是），`classification.rs` 又轉一次。洞察改讀使用者打的 `term`，造訪事實只合併空白、保留大小寫（`typed_query`）；分組、改寫判斷、query family、drill-in 原本就經過 `normalize_query` / `search_family_key`，不受影響。洞察規則版本 visit-derive v4 → v5，既有存檔打開時自動重建（用戶真實資料上次這種重建約 1 分鐘）。
  - E2E：`insights-counts.spec` 的常搜尋驗每個晶片顯示的是那組最新一次打的樣子（fixture 最後一次是「SQLite WAL Mode」），次數與順序照舊。

- [x] **WORK-ASK-2026-10** — 助理的對話與 agent（用戶 2026-10-12）
  - 讀先：`docs/features/intelligence.md`（Ask）、`docs/architecture/ai-security-posture.md`。
  - 現象：使用者說「你隨便做」，agent 先回中文說要挑一個做，查了兩次存檔後改用英文說「沒看到問題，你想知道什麼」。
  - [x] 1. 寫下會怎麼錯，再修 agent：(a) 每輪先送約 5K token 的英文系統說明與工具說明，又不知道模型的 context 有多長（寫死 110K），LM Studio 塞不下就從中間截掉，使用者那句剛好在中間——從服務讀模型的 context 長度（`/api/v0/models`）定預算，縮短說明，超過時明說而不是讓服務默默截；(b) 給模型的文字全是英文、沒叫它用使用者的語言回答——加上「用使用者最新一則訊息的語言回答」；(c) 使用者把選擇交給它時要自己挑一件事做，不要再問；(d) 前端的 persona 是第二個 system message，很多模板會忽略——併成一個；(e) 每一輪的文字直接接成同一段回答——工具前的話放進思考步驟，答案只放最後一輪；(f) 每輪上限 1200 token 連 Qwen3 的思考也算——照模型調高。
  - [x] 2. context 用量給使用者看（用戶 2026-10-12）：輸入框旁顯示這段對話用了多少／模型的 context 長度（例如「4.6K / 8K」），接近上限時提醒，超過時明說「這段對話超過模型的 context，最前面或中間的內容會被截掉」並給修法（在 LM Studio、Ollama 把模型的 context 調大，或開新對話）；讀不到 context 長度時寫「不知道上限」而不是猜。用量照服務回報的 `prompt_tokens`，送出前用估算。
  - [x] 3. 對話：使用者訊息可以編輯，從那則重來、後面的丟掉（用戶選的）；完成的回答也能重新產生（重試已寫好，只在出錯時顯示）；在輸入框選服務與模型（請求加 `model`，對話記下用的服務與模型，每則回答記下是哪個模型寫的）。三語。
  - [x] 4. 重開對話與當下看到的要一樣（2026-10-12 `ask-chats.spec` 找到）：token 數當下是最後一次請求的、重開後是整個回答加總（`hydrate_messages`），變成兩倍；引用頁當下照搜尋順序、重開後照 visit id（`transcript.rs` 的 `ORDER BY run_id, history_id`），「在 History 打開」可能指到別頁。
  - [x] 5. E2E：本機假的 LLM 服務（腳本化回應、會呼叫工具、回報 context 長度）：工具呼叫後的回答用使用者的語言、只顯示最後一輪；context 用量照服務回報顯示、超過時提醒；編輯中間的訊息後後面的被丟掉、重新回答；重新產生；換模型後請求帶新的模型。
  - [x] 6. 文檔、CHANGELOG。
  - 結果（2026-10-13）：一則 system message（規則在前、使用者的指示在後），系統與工具說明約 5K → 2K token；context 從服務讀、送出前估，放不下就不送並說明（`contextTooSmall`）；每輪回答空間是 context 的四分之一（1K–8K，未知時 4K）。輸入框旁有模型選擇與 context 用量。使用者訊息可編輯（後面的丟掉）、完成的回答可重新回答；每則回答記下模型（`agent_runs.model`，schema 改了：用戶資料裝新版前要手動補，見記憶）。重開後 token 總數與引用順序跟當下一樣。工具不認得的參數改成拒絕並列出合法參數（qwen3.6 經 LM Studio 會把參數名寫壞，之前默默查錯）。用 LM Studio 的 qwen3.6-35b-a3b-splash 實測四種問題都對（`docs/features/intelligence.md` §2）。E2E：`ask-agent.spec`（三條）、`ask-chats.spec` 重開那條改成比對 token 與順序。
  - 順手：測試用的匯出延遲改成照時鐘配速（macOS 會把背景程式的短 sleep 拉長，0.5 ms 變 15 ms，`export.spec` 兩分鐘逾時）。

- [x] **WORK-UI-POLISH-2026-10** — 用戶 2026-10-12 看到的介面問題
  - 讀先：`docs/design/` 核心四份、`docs/design/back-forward-window-frame-tradeoff.md`。
  - [x] 1. 「反覆回來看的主題」（Home 與洞察）的色點換成圖示：頁面用它網站的 favicon（`SiteIcon`），搜尋用搜尋圖示；色點是照抄原型的，顏色沒有意義。
  - [x] 2. 捲動區底部的亮帶：`ScrollList`（`insights/parts.tsx`）的淡出是一層「卡片色」，卡片色是半透明白，深色模式下疊出一條亮帶，還蓋住整一列。改成對捲動區本身做 `mask-image`（內容淡出到背後的顏色），約 20 px，只在那一邊還有內容時出現；`ScrollList` 搬到 `components/app/` 共用。
  - [x] 3. Backup 的「來源」：按瀏覽器分組、可收合（用戶選的）：每組一列寫圖示、幾個設定檔、總造訪數、開了幾個、最差的狀態；超過 3 個設定檔的預設收起，有問題的預設展開；找不到的合成「未找到 N 個」。
  - [x] 4. History 時間軸：時間欄 40 px 放不下「晚上7:23」就折成兩行（改寬、不折行、不用 mono）；段落標題重複「晚上」（用 `formatRange` 寫成「晚上7:02–7:23」，換掉那個 commit 圖示）；同一段裡連著造訪同一網址合成一列、標 ×N（用戶選的），點開看得到每次的時間，`?visit=` 仍找得到每一筆；列高不變、仍虛擬化。
  - [x] 5. 上一頁 / 下一頁與 Windows、Linux 的外框（`back-forward-window-frame-tradeoff.md` D，用戶選的）：導航列頂端放上一頁 / 下一頁（沒有時變灰），⌘[ / ⌘]、Alt+← / Alt+→、滑鼠側鍵；Windows、Linux 不用系統標題列，主面板上邊距加大，視窗按鈕畫在底層右上角，Windows 11 的 snap layouts 用 `windows` crate 回應 `WM_NCHITTEST`；導航列的品牌標誌拿掉。要在 Windows 實機確認（縮放邊、拖到螢幕邊、snap layouts、深淺色）。
  - [x] 6. E2E 與在真的 Tauri 視窗看過（`ui-review-guardrails.md` §7）；文檔（`screens-and-nav.md` §導航照 D 改）、CHANGELOG。
  - 結果（2026-10-13）：主題列用網站的 favicon（後端多回 `site`）或搜尋圖示；`ScrollList` 搬到 `components/app/`，淡出改成捲動區本身的 `mask-image`；Backup 的來源按瀏覽器分組（兩個以上設定檔才分組，沒有歷史的設定檔另成一組、預設收起）；時間軸的時間欄 64 px 不折行，段落標題用 `formatRange`，連續同一網址合成一列 ×N，詳細面板列出每次時間、每次都能選，`?visit=` 照樣找得到；導航列頂端是上一頁 / 下一頁（⌘[ / ⌘]、Alt+← / Alt+→、滑鼠側鍵），品牌標誌拿掉；Windows、Linux 關掉系統標題列，視窗按鈕自己畫。網站圖示的備用字母改由 CSS 畫，不再算進列的文字（複製或讀一列時不會多出一個字母），顏色照去掉 `www.` 的網域算，同一個網站到處同色。看畫面時另外找到兩個：時段標題寫「16 pages」其實是造訪數，合併後列數比它少，改寫「16 visits」；洞察的快照（`intelligence_overview_snapshot.rs`）裡沒有新的 `site`，既有存檔打開時主題列仍是通用圖示，快照版本 v4 → v5，舊快照會重算。E2E：`shell-and-lists.spec`（四條）。
  - 沒做完的：Windows 11 的貼齊版面，與 Windows、Linux 的實機確認——這台 Mac 編不了 Windows 版，搬到 BACKLOG `WORK-WINDOWS-SNAP-LAYOUTS`。在這台 Mac 上用 demo 資料（`dev:demo`）在瀏覽器裡看過 Home、Insights、Backup、History 的淺色與深色；Tauri 的 WebKit 視窗沒有另外截圖。

（用戶 2026-10-13：「把所有任務都做完再跟我回報」，包括這個 session 找到、記進 BACKLOG 的。以下從 BACKLOG 搬上，照順序做；`WORK-REKEY-STALL` 等重現；14.4M 實測 `WORK-SCALE-BENCH-RERUN` 照用戶的話放最後。）

- [x] **WORK-HISTORY-EXPORT-SAVE-DIALOG** — 歷史匯出也該問存在哪裡（2026-10-13，對話匯出改成跳儲存對話框時找到）
  - 現象：Settings → Storage →「匯出歷史」一律寫進 PathKeep 自己的 `exports` 資料夾（在應用程式資料目錄裡，平常沒人看），「刪除所有資料」會一起刪掉，「釋放空間」也列得出來。使用者匯出的檔案是要拿走的，不是 app 的暫存。
  - 方向：跟 `export_ai_conversation` 一樣，開始前由後端跳系統的儲存對話框（建議檔名、預設「下載」），之後照舊有進度、可停止，暫存檔寫在目標旁邊、完成才換上（`atomic_durable_write_with`）；取消對話框什麼都不做。`exports` 資料夾之後只剩舊檔，「釋放空間」照舊能清。E2E 用 `PATHKEEP_TEST_SAVE_DIR`，`export.spec` 改讀那裡。
  - 做了（2026-10-13）：`export_history` 先由後端跳儲存對話框（建議「PathKeep history 日期.副檔名」、預設「下載」、依格式的篩選），回 `null` 表示關掉了；`vault_core::export_history` 改成接目標路徑，暫存檔在目標旁邊，下次匯出到同一個資料夾時清掉一小時以上、PathKeep 自己的 `.pk-durable-*` 暫存。儲存對話框的 helper 搬到 `worker_bridge/save_dialog.rs`，對話匯出共用。按鈕改「Export…」（三語），對話框開著時沒有進度、「停止」不能按。順手刪掉沒人呼叫的 `export_search_history` 與 `export_query` 沒用到的金鑰參數。`exports` 資料夾照舊建立（搬家檔在瀏覽器模式下的預設位置還在那），只是不再放歷史匯出。
  - E2E：`export.spec` 從 `PATHKEEP_TEST_SAVE_DIR` 讀，驗檔名、toast 上的路徑、`exports` 裡沒有新的匯出；停止後連暫存檔都沒有。關掉對話框那條路 Playwright 碰不到。

- [x] **WORK-NOTE-SAVE-FLAKE** — 筆記偶爾沒存下來（2026-10-13 寫 history E2E 時看到一次）
  - 現象：`history-tools.spec` 的「a note is found by its words, in either script, until it changes」一次失敗：第二頁的筆記沒有存下來，之後用筆記的字搜不到它。其他每次都過。
  - 已知：`note-editor.tsx` 在停止輸入 0.8 秒後存，面板換到別頁時把還沒存的那次用原來的網址送出；照程式看不會丟。那次沒留下 trace（跟另一組 E2E 同時跑，產物被蓋掉）。
  - 方向：重跑那條直到失敗並留下 trace，看是沒送出、送出失敗（畫面會寫「沒存下來」）還是存了但搜尋索引沒跟上；找到時序再修，E2E 加一條快速換頁後筆記仍在。
  - 結果（2026-10-13）：是測試的時序，不是產品。失敗的那一版在點下一頁之後立刻打字，沒等詳細面板換頁（選取經過網址，面板晚一拍才換），字打進了還開著的上一頁的筆記框，存到上一頁；之後那條改用 `select()`，等面板標題換成新頁才打字。產品這邊筆記框以網址為 key，跟標題同一次 render 換掉，看到哪頁就存到哪頁。現在的版本單獨連跑 20 次、CPU 全滿時再 20 次都過。
  - E2E：`history-tools.spec` 加「a note typed just before moving to another page is saved on its own page」：在 0.8 秒自動儲存之前換頁、再換回來，兩頁各存自己的筆記（連跑 10 次）。

- [x] **WORK-UPGRADE-LOCKED-FLAKE** — 從 0.3.0 升級時偶爾停在「存檔已加密」（2026-10-12 本機 gate 看到一次）
  - 現象：`upgrade.spec` 解開 0.3.0 的 App Lock 之後，應該出現「Updating your archive」，那一次卻是「Your archive is encrypted」（`archive-locked`，要密碼解鎖新格式的存檔）。資料夾裡只有剛解開的 0.3.0 檔案（spec 先確認沒有 `config.json`、也沒有 `history-vault.db`）。同一份程式碼前一次與後一次的完整 E2E 都過（75 / 76 個）。
  - 疑點：`session.tsx` 的順序是 App Lock → recovery → upgrade → archive-locked；解鎖後重新判斷時，「是不是舊格式」那一步若讀失敗或讀到還沒寫完的狀態，就會落到 archive-locked。使用者遇到的話，會被要求用 0.3.0 的密碼解鎖一個不存在的新存檔。
  - 證據：那次的 `error-context.md`、trace 與 app 的執行緒堆疊在 2026-10-12 的 `artifacts/e2e/`（之後的 run 會蓋掉；要重現就重跑 `upgrade` 專案直到失敗，保存那次的產物）。
  - 方向：先找出解鎖後判斷舊格式的那條路（session 狀態與後端的升級偵測命令），寫下它在什麼時序下會答錯，再修；E2E 連跑多次證明。
  - 根本原因（2026-10-13）：`session.tsx` 只記「檢查過升級」（`upgradeChecked`），沒記檢查的結果。第一次走過關卡時發現要升級、切到升級畫面；之後只要再走一次——開發模式下 React 會把第一個 effect 跑兩次，解鎖後也會再走一次——就跳過檢查，讀到加密、打不開的存檔，改顯示「存檔已加密」。兩次同時走時，誰晚結束誰決定畫面，所以時好時壞。正式版沒有 StrictMode 的雙跑，但解鎖或重新走關卡一樣會碰到。
  - 修法：記下結果（未知 / 待升級 / 不用），待升級時每次都回到升級畫面，升級畫面交出轉好的存檔（`enter`）才算不用；關卡改成一次只走一遍，期間再被叫就在結束後多走一遍；升級檢查本身出錯時顯示錯誤，不再當成「不用升級」往下走。
  - 證據：只做「一次只走一遍」時，`upgrade` 專案單獨跑（`--no-deps`）每次都停在「存檔已加密」（trace：第一遍 `assess_archive_upgrade` → 升級畫面，第二遍沒有檢查、`app_snapshot` → 已加密）；兩項都改之後，新資料夾上連跑 3 次都過（第 4 次編譯時撞上我改到一半的 Rust，不算）。

- [x] **WORK-JOB-HISTORY-PAGING** — Background work 看得到全部的工作紀錄，翻頁不漏（2026-10-12 修 `queue_history_dispatch_preserves_every_cursor_page` 時找到）
  - 讀先：`docs/features/intelligence.md`（Recent-job snapshots 一段）、`vault-core/src/intelligence_runtime/snapshot.rs`（`load_job_page` 與 recent jobs）、`vault-core/src/ai_queue/store.rs`（`list_jobs`）。
  - 現象：Background work 只顯示兩個佇列的第一頁；後端已有 `list_ai_jobs` / `list_intelligence_jobs` 接著讀，但前端沒用，更早的工作在畫面上找不到。
  - 根本原因（要先修）：Insights 工作的清單按 `updated_at DESC, id DESC` 排，游標也是 `(updated_at, id)`。工作一跑、一回報進度，`updated_at` 就變，翻到一半跑完的工作會跳到游標前面，接下來的頁就漏掉它；已讀過的工作再變動也可能重複出現。最小重現：37 個 Insights 工作、每頁 5 筆、佇列不暫停，邊跑邊翻，8 次有 7 次只讀到 36 筆。AI 工作的清單按 `id DESC` 排，不受影響。測試現在暫停佇列，只證明游標本身走得完。
  - 方向：Insights 清單改成跟 AI 清單一樣按建立順序（`id DESC`）翻頁，recent jobs 快照與它的游標一起改，`idx_intelligence_jobs_recent` 不再需要；狀態變動照樣更新已載入的列，但不改它們的位置。然後前端在 Background work 捲動載入更多（虛擬化、三語的載入 / 讀完 / 失敗狀態），E2E 在佇列跑著時翻完全部頁，數目對、不重複。
  - 做了（2026-10-13）：原本的方向是改成按 `id` 翻頁，寫到一半發現不行：Insights 的重建沿用同一筆工作（同一個 dedupe key 再排一次），按 id 排它會留在很後面，使用者按「重建」後在前五筆看不到它。改成新欄位 `intelligence_jobs.list_order`：加入時與「刻意再排一次」（同 dedupe key 再加入、重試）時取下一個號，跑、回報進度、完成都不動；清單照它新到舊、游標就是它（schema v1 原地改，`idx_intelligence_jobs_recent` 換成 `idx_intelligence_jobs_list`；用戶真實資料裝新版前要手動補，見記憶）。工作只會往上移，重讀第一頁就會在最上面看到。AI 佇列照舊按 id。
  - 前端：兩個佇列的清單都先顯示五筆，「顯示全部」展開成虛擬化清單（每列量高度），捲到底附近讀下一頁（每頁 50），有載入中、全部讀完、讀取失敗加重試三種狀態（三語）。佇列在跑時，已讀的每一頁每 2 秒重讀，所以工作在哪一頁都看得到現在的狀態；收起時只留第一頁。取消正在跑的工作時照點的那列判斷要不要說「已要求停止」（之前查快照第一頁，深處的工作會說錯）。
  - E2E：`background-work.spec` 加「the whole job history pages through while the queue works, each job once」：加 60 個很快跑完的 Insights 工作，佇列跑著時從後端每頁 5 筆讀三遍，每遍數目對、不重複；Settings 裡展開捲到底，看到的工作數等於總數，最上面是最後加的那個。

- [x] **WORK-AI-RUNS-AUDIT-VIEW** — AI 的 run 在哪裡給人看（2026-10-12 `WORK-RUN-LIFECYCLE-GUARDS` 找到）
  - 現象：索引建置（`ai_index`）、助理回答（`assistant`）與每次 MCP 查詢（`mcp_query`）都寫進 `runs`，以前只出現在 Backup 的「最近的執行」，寫成備份的「0 個來源 · 0 筆新造訪」，還把備份擠出 12 筆。現在那裡不列它們，畫面上就沒有地方看得到；MCP 查詢是外部工具讀了哪些歷史的審計，應該看得到。
  - 方向：先決定放哪（Settings → AI，或 Background work）、列什麼（查了什麼、回了幾筆、哪個工具），再做讀取命令與畫面（三語、虛擬化）。
  - 決定（2026-10-13）：放 Settings → AI，MCP 開關下面一列「其他 App 讀了什麼」；只列 MCP 查詢——那是外部工具讀了哪些歷史的審計，別處看不到。索引建置（`ai_index`）在 Background work 的工作清單已經看得到；舊的 `assistant` run 只來自已刪的排隊提問，歸 `WORK-ASSISTANT-JOB-TYPE`。
  - 做了：`load_mcp_queries`（新到舊、游標分頁，`runs(run_type, id)` 新索引；存檔 schema v1 原地改，用戶真實資料要手動補，見記憶）；每列寫 tool、搜了什麼、限哪個網站、幾頁符合、時間；虛擬化、捲動讀下一頁，載入 / 讀完 / 失敗三種狀態，三語。MCP 關掉後有紀錄仍顯示。
  - E2E：`mcp-log.spec`（新）：開 MCP、照 Settings 列出的命令啟動 MCP server（`support/mcp-client.ts`，stdio JSON-RPC），呼叫 `archive-status`、`search-history`、限網站的 `search-history`，清單新到舊三筆、結果數等於 App 拿到的數、限網站那筆寫出網站；關掉 MCP 後仍在。
  - 補（2026-10-13，旁審指出）：每列原本寫的是整個存檔「符合幾頁」（`total`），不是那次交給 App 的頁數（一頁、最多 50）——稽核畫面把外流說得比實際多。`mcp_query` run 多記 `returned`，畫面寫「交出 M 頁（符合 N 頁）」；之前的紀錄只寫「符合 N 頁」。E2E 改驗 `limit: 5` 的查詢寫出交出的頁數與符合的頁數。

- [x] **WORK-ASSISTANT-JOB-TYPE** — AI 佇列裡的「助理」工作已經沒有來源（2026-10-13 盤點 `WORK-TEST-CUT-2026-10` 刪掉的程式時找到）
  - 現象：Ask 從 v0.4 起走串流（`ai_chat_send`），排隊提問的命令與 `enqueue_assistant_job` 都已刪掉；佇列仍認得 `assistant` 這種工作，會領取、執行、重播（`vault-worker/src/intelligence/ai_queue.rs` 的 `complete_claimed_assistant_job` 等），只會碰到舊存檔裡留下的列。
  - 方向：決定舊列怎麼處理（執行一個很久以前的問題沒有意義，應該標成取消並在 Background work 說明），再拿掉這種工作的執行路徑與計數；文檔 `desktop-command-surface.md` 同步。
  - 做了（2026-10-13）：舊列在存檔打開時（`recover_owner_claims`）標成 cancelled、`error_code = assistant-retired`，已完成的不動；佇列只領 index-build / index-clear；`replay_ai_job` 拒絕 assistant；計數只算索引工作（`indexQueued` 與總數因此一樣）。Background work 對這種工作寫「Ask 已經不在背景回答問題……請在 Ask 裡再問一次」（三語），不給「重跑」。刪掉執行路徑：`complete_claimed_assistant_job`、`ai/assistant.rs`（`answer_history_question*`、寫 `ai_assistant_runs` 的那段）、沒人讀的 `load_assistant_run_response`、只有它用的 rig `SearchHistoryTool`、前端沒人用的 `AiAssistant*` 型別。`ai_assistant_runs` 表留著：裡面是 v0.3 存下的回答，是使用者的資料，搬家也帶走。
  - 測試：E2E 造不出舊的排隊提問，所以照「先寫會怎麼錯」寫一條 Rust 測試（`ai_queue/tests.rs`）：很久以前的問題被送去模型、永遠「等待中」並被計數、「重跑」又排回去、當年回答過的被改寫——四項都驗。

- [x] **WORK-PROJECT-PATHS-V04** — `ProjectPaths` 的資料庫路徑還是 v0.3 的（2026-10-13 修 Settings → Storage 時找到）
  - 現象：`config.rs` 的預設是 `history-vault.sqlite`、`source-evidence.sqlite`、`history-search.sqlite`、`history-intelligence.sqlite`、`agent.sqlite`；`Vault::open` 再把其中四個改成 `.db`，搜尋那個沒改（v0.4 的搜尋索引是 `derived/search-index` 資料夾）。沒有經過 `Vault` 的讀者（`app.rs` 回給介面的 `searchDatabasePath`）拿到的是不存在的檔案；Storage 用量曾因此少算搜尋索引、對話與 WAL。
  - 方向：先列出誰還需要 v0.3 的路徑（v0.3 → v0.4 轉換要找舊檔），把它們改成明說「舊格式」的欄位；其餘全部用 `vault_store::Paths` 的布局，`search_database_path` 換成搜尋索引資料夾。
  - 做了（2026-10-13）：舊欄位名全部拿掉，每個用到的地方都編譯失敗、逐一決定要哪一個，沒有一處默默換意思。v0.4 的檔案是 `archive_db`、`source_evidence_db`、`intelligence_db`、`agent_db`（值取自 `vault_store::Paths::under`，布局只有一個來源）與 `search_index_dir`；v0.3 的五個 SQLCipher 檔放進 `ProjectPaths::legacy`（`LegacyPaths`），只有偵測「還沒轉換的存檔」與轉換器（`vault-convert-sqlcipher` 全部）讀。`Vault::open` 不再改寫路徑。原本經過 `Vault` 才讀 `.db` 的（備份 manifest、doctor、加密標頭、寫鎖）改用 `archive_db`；沒經過的（啟動時判斷要不要轉換、密碼解鎖前的檢查、archive_availability）明寫 `legacy.archive` 或兩者。另外 9 處手拼 `archive/history-vault.db`、2 處手拼 `derived/search-index` 改用欄位。介面拿到的 `searchDatabasePath` 改名 `searchIndexDir`，指到真的存在的資料夾（介面沒有讀它）。
  - 測試：行為沒有變，靠既有的轉換、升級、復原、清除與 E2E（`upgrade.spec`、`move.spec`、`wipe.spec`）驗。

- [x] **WORK-TEST-CUT-FINDINGS** — 清 unit test 時讀程式碼找到的（2026-10-12，都還沒重現或修）
  - 匯入時網址缺失的那筆造訪被跳過，之後的造訪把游標推過它（`consumer.rs`；舊審查的 A3，pin 住它的測試已刪）：那筆造訪不會再被讀到。
  - Browser Direct 的備用複製（`takeout/browser_history/staging.rs:232-279`）沒有一般備份（`chrome/staging.rs:170`）那段寫到一半的日誌復原；複製到正在寫的 History 時大概會像以前的備份事故一樣以 `SQLITE_READONLY_ROLLBACK` 失敗。
  - `agent_harness.rs:507`、`:738` 用 `let _ =` 丟掉 `record_citations` 的結果：存引用失敗時，重開的對話只有答案沒有來源，也沒有錯誤。
  - `trim_torn_tail`（`backfill.rs:737`，向量檔寫到一半崩潰後的修復）沒有任何測試，E2E 也碰不到：補一個先寫失敗方式再寫的測試。
  - 內容抓取的 `#[cfg(test)]` 版 `url_target_is_blocked`（舊審查 P0 #4）還在：測試走的不是 production 的檢查。
  - 結果（2026-10-13），每一項都照「先寫會怎麼錯」補了測試：
    - 缺網址的造訪：Chromium 讀造訪時本來就 JOIN `urls`，每筆都帶著網址與標題，所以存檔裡沒有它的網址只可能是我們漏讀了那列。改成用造訪帶的網址寫入那列（`url_of_visit`，計數照舊由之後讀到的那列補上），造訪照存、游標照走；`urls_from_visits` 記數。測試：`rowid_resume_tests::a_visit_whose_url_row_is_missing_is_kept_with_its_address`。
    - Browser Direct 的備用複製：跟一般備份共用同一份 `chrome::stage_sqlite_file`（線上備份 → 失敗時原始複製加 sidecar → 把熱日誌 / WAL 折回主檔），刪掉匯入自己那份（少了恢復與 busy timeout）。測試：寫到一半、留下熱日誌的 History 照樣匯入，只含已提交的資料。
    - 存引用失敗：不再 `let _ =`。回答已存、引用沒存時多一則提示 `sourcesNotSaved`（三語：現在看得到，重開時不會顯示）；最後一輪的回答或降級回答沒存下來時，跟其他步驟一樣以錯誤結束，不再假裝完成。
    - `trim_torn_tail`：向量檔與造訪對照表各一條測試，驗只切掉半筆、完好的不動、檔頭裡斷的不切、不存在的不建、切完接著寫讀得對。兩條都過，程式本來就對。
    - 內容抓取的 `#[cfg(test)]` 檢查：刪掉那份雙胞胎；`net_guard` 只在測試把「查名稱」換成固定表（localhost、`*.internal.test`、`*.invalid`），其餘照 production 的分類跑。

- [x] **WORK-REFACTOR-INDEXING**（用戶 2026-06-21 指示，承巨檔審計）— `ai/indexing.rs` 拆分重構。詳見 `main` 上的 STATUS。
  - 2026-10-13 確認：2026-06-21 已做完（`8ba8df08`：拆成 `ai/indexing/{mod,backfill,candidates,store_rows,content}`，抽出 `DedupTracker`），只是這裡沒勾。附帶的兩件：`ai/search.rs` → `ai/assistant.rs` 已無意義（舊的 assistant 已刪，`WORK-ASSISTANT-JOB-TYPE`）；`repo-baseline.md` 的巨檔清單重新量過（53 → 11 個），還要拆的程式碼列在那裡。

- [x] **WORK-AI-INDEX-CONTROL** — 語義索引由用戶控制，存檔不自動測試（用戶 2026-10-15；併入 BACKLOG 的 `WORK-AI-INDEX-OBS-A`）
  - 讀先：`docs/features/intelligence.md`（§5 AI 服務、語義索引）、`docs/design/` 核心四份、`docs/architecture/desktop-command-surface.md`。
  - 現象（2026-10-15，LM Studio 日誌）：存檔後同時送 embedding 與聊天的健康檢查。LM Studio 開著「JIT 載入新模型時卸載上一個」，兩個模型互相踢掉，兩邊都報錯（`Operation canceled`、`Engine protocol startup was aborted`）。換 embedding 模型就立刻全量重建（`use-semantic-index.ts` 的 `chooseModel`），新增 / 編輯服務後直接 `void test(id)`。跑幾小時的建置沒有暫停；AI 頁沒有取消，也沒有去後台任務的連結。取消一個建置後另一個照跑：每次換模型都排一個新的全量重建，佇列不去重。
  - 取消了還在跑（2026-10-15 14:08 取消，LM Studio 日誌空了 10 分鐘，14:18:49 又開始送）：定時備份後的「自動更新索引」排了一個增量任務，增量會把還沒算的造訪全部算完，等於把剛取消的全量建置接著跑。`autoIndexAfterBackup` 是開語義搜索時 `enable()` 默默設成 true 的，畫面上沒有這個開關。後台任務頁看不到這個新任務：佇列一閒下來就停止輪詢（`use-background-work.ts` 的 `aiActive`），別處排進來的工作不會出現；AI 頁的進度也只看自己按下去的建置（`watchBuild`）。
  - 用戶 2026-10-15 同意的方向：
  - [x] 1. 存檔不送推理請求：只讀模型清單（不會讓服務載入模型），回報連得上、有沒有這個模型；真正的推理只在按「測試連線」時做，onboarding 完成時也一樣。連線測試的聊天改成一次普通 completion（現在是帶工具的 rig `Agent`，`max_tokens` 4096）。
  - [x] 2. 換 embedding 模型不自動重建：先說要重建幾條，按了才開始（PME）。新索引建好之前舊索引照常提供搜索，建好才切換、才刪舊的（現在下一個工作一開始就刪）。同時只有一個全量建置，再排一個就取代還沒開始的那個。
  - [x] 3. 暫停 / 繼續：正在跑的建置能停到 `paused`（不是 `cancelled`），停在已寫進磁碟的那一批，重開 app 仍是暫停，繼續時從游標接著跑。服務載不了模型或連不上時自動暫停並寫明原因，不再直接失敗、逼人從零重建。重試分類看整條錯誤鏈：現在只比對最外層訊息，逾時與傳輸錯誤都被當成不可重試。AI 頁的進度列旁放暫停 / 繼續 / 取消，以及去後台任務的連結。用戶停下的建置，備份後的自動更新不得接著跑：索引還沒建完時，備份後只排新造訪，而且只在建置不是暫停 / 取消時排；「備份後自動更新索引」要在畫面上看得到、關得掉，不再默默打開。後台任務頁與 AI 頁看得到任何來源排進來的工作（推送，或頁面開著就一直輪詢）。
  - [x] 4. 進度：一批（64 條造訪）就是一個 HTTP 請求，進度在那批寫進磁碟時記下，再細就得把批次切小、拖慢吞吐，所以不另做推送：AI 頁或後台任務頁開著時每秒讀一次佇列狀態（現在只在自己按下的建置期間每 2 秒讀），數字從上一個值平滑數到新值，顯示這幾十秒量到的速度與剩餘時間。文案的「頁面」改成實際數的東西（現在數的是造訪）。後端照 `src/lib/types/intelligence.ts` 的 `SemanticIndexState` 回報選的模型、搜尋正在用的索引、建置與暫停原因。
  - [x] 5. 內建模型在畫面上說清楚：靜態 embedding，非常快，但不懂上下文，品質比 transformer 模型差。
  - [x] 6. E2E（假的 embedding 服務）：存檔不打 `/embeddings`；換模型不建置，按了才建，建置中搜索走舊索引；暫停後重開 app 仍暫停，繼續後已送出的頁不重送；服務回「Failed to load model」時自動暫停並顯示原因。三語。
  - [x] 7. 文檔、CHANGELOG。
  - 進度（2026-10-15）：前端照 `SemanticIndexState` 寫好（`use-semantic-index.ts`、`use-index-pace.ts`、`semantic-row.tsx`，後台任務頁的暫停 / 繼續與誰暫停的），存檔只讀模型清單（`use-ai-providers.ts` 的 `check`，`apiRootOnly`：只讀請求實際會去的 API 根下的 `/models`；LM Studio 的 `/api/v0/models` 在伺服器根，位址多了一段路徑時照樣讀得到，檢查會說沒問題而請求會失敗，`ai-services.spec` 抓到的；存檔時也清掉之前那次測試的結果），開語意搜尋與「建立索引」一律送 `fullRebuild: false`（空索引就是第一次建、沒建完的只補缺的，只有「重建」從零開始），文案三語；`check:js` 過。E2E 已改寫待跑：`semantic-index.spec`（存檔不送文字、崩潰後接著跑、暫停後重啟與備份都不動、繼續後不重送、換模型不建且搜尋用舊索引、建好後舊索引的檔案刪掉）、`ai-services.spec`、`ask.spec`。後端交給 Codex（上面 1–4 的規則加 `SemanticIndexState`、`pause_ai_job`、不改 schema：暫停用 `stop_requested = 2`，誰暫停的記在 `error_code`，「完成」看 `ai_index_ledger.state`），等 `WORK-AI-AGENT-TURNS` 的 Codex 工作合併後開始。
  - 後端（2026-10-15，Codex 寫、審查後再修一輪，已併進工作區）：`semantic_index.rs`（選的模型、搜尋用的索引、建置狀態）、`ai_queue/index_control.rs`（同一組合去重、手動建置先取消別的模型的工作、備份後只在索引完整時更新、舊格式沒記模型的工作開機時取消、不刪檔）、`embedding_error.rs`（服務錯誤有型別，重試完就以 `service-unavailable` 暫停），`pause_ai_job`。Ledger：取消、暫停、建置失敗都是 `incomplete`，只有建置中的會被降級，不清空的更新保留 `ready`；舊索引在新的建完、確定成功後才刪。內建模型照模型目錄留一份在記憶體（`embedding_static/cache.rs`，之前每次搜尋讀兩次 512 MB），查詢路徑走 in-app 引擎（`WORK-AI-EMBED-INAPP` 1 一起修了）。索引寫入一次一個（行程內的鎖，`run_ai_queue_jobs` 忙時不等）。設計與取捨見 `docs/architecture/semantic-index-control.md`。
  - 審查找到、已修：前端「建立 / 繼續」原本送 `scope: "full"`，後端把它當全量重建，每次都先清空，改送 `incremental`；取消一個沒跑過的排隊工作會把完整的索引降級，下一個工作就刪了它；清理舊檔失敗會降級剛建好的；鎖中毒會卡住佇列；重試每秒輪詢。E2E 跑出來、已修：建置結束後快照沒重讀，畫面停在舊數字；換模型後 History 把語意搜尋關掉了（`aiStatus.ready` 只看選的模型，改成看搜尋實際在用的索引）；`backup.spec` 原本在索引沒建完時期待備份排更新，改成先用假服務建完整再測。

- [x] **WORK-AI-AGENT-TURNS** — Ask 在工具出錯後忘了問題（用戶 2026-10-15）
  - 讀先：`docs/features/intelligence.md`（Ask）、`docs/plan/program/ai-redesign-2026/02-architecture-decisions.md` §B §F、`docs/architecture/ai-security-posture.md`。
  - 現象（2026-10-15 13:34，`qwen3.8-27b-splash`，LM Studio 日誌）：問「總結一下這週」。第 1 輪參數名寫壞（`end_date `、`end_date2`，值成了 `2026`）。第 2 輪模型重複寫同一個參數，LM Studio 在串流中途回錯誤；rig 0.34 把錯誤當解析失敗丟掉（`Failed to parse SSE message` → `continue`），把半截參數當完整的 tool call 交出來，我們照著執行。第 3 輪那個 call 以 JSON 字串接回歷史（`llm.rs:320` 的 `.to_string()`，rig 再序列化一次），template 的 `arguments|items` 迭代不了：送進去的 prompt 從 2,253 縮到 1,804 token、cache 0，模型說「用戶發了空訊息」，那段問候成了答案。
  - Splash 是推理引擎（speculative decoding，target 是 `mlx-community/Qwen3.8-27B-4bit`），不是微調；它跑錯時先查我們給的輸入（用戶 2026-10-15）。已看到的：每個請求都硬送 `temperature: 0.2`（`llm.rs:235`、`AiProviderConfig` 預設），模型自己的生成設定是 1.0 / top_k 20 / top_p 0.95，Qwen 說思考模式用低溫或 greedy 會重複，而 LM Studio 的錯誤正是「model repeated a tool parameter」（`WORK-ASK-2026-10` 時 qwen3.6 也寫壞過參數名）；思考內容沒接回去，但這個 template 預設保留思考（`preserve_thinking`）；壞掉的 call 原樣接回歷史；送出時模型還沒載入就讀不到 context，`max_tokens` 退回 4096，也不檢查放不放得下；預設 persona 那句跟規則重複。
  - [x] 1. 拿掉採樣參數與不必要的 `max_tokens` 之後，在 LM Studio 上用同一個模型重放這段對話，數參數寫壞的次數；還會寫壞就接著看工具說明、參數數量、系統提示。照量到的改，不猜。（2026-10-15 用 E2E 的合成資料跑了一次，`qwen3.8-27b-splash` 問「總結一下這週」：4 個請求、11 次工具呼叫，參數都是物件、沒有一次寫壞或失敗，日期從今天推到本週一，繁中作答、內容與數字都出自工具結果；LM Studio 日誌裡請求只帶 `model`、`stream`、`stream_options`，前幾輪的思考逐輪接回。模型把 10/15 說成週五（其實週四），是它自己推星期錯了，工具結果只給日期。system 仍是陣列，這個 template 處理得了。）
  - 用戶 2026-10-15 決定：rig 升到最新（0.44），之後不 pin 這個版本；**不送任何採樣參數**（temperature、top_p、top_k），只送必要的參數，思考模型上這些參數的效果很微妙。`max_tokens` 同理：OpenAI 相容的請求不送，只在 API 要求時送（Anthropic）；context 放不放得下的檢查照舊在本地留回答空間。
  - [x] 2. 傳輸層：升 rig 0.44（用戶 2026-10-15 同意，02 §B「只用 rig 的 client」不變）。0.44 讀碼已見：串流中的錯誤當失敗，參數照物件存，被截斷的 call 不算完整，記 finish reason，思考照它進來的欄位接回去，`OptionalBearer`；system 仍是陣列，沒有 LM Studio 方言。思考接不接回去要照模型 / 端點決定（DeepSeek 帶工具時必須接，Cerebras 拒收 `reasoning_content`，Qwen3.6+ 的 template 預設保留）。
  - [x] 3. 不管選哪個傳輸層都要做：參數正規化與驗證，錯誤寫明哪個路徑、收到什麼；出錯或被截斷的那一輪不執行任何 call，叫模型重發；壞掉的 call 接回歷史一律用 `{}`，原文與錯誤放進 tool result（`llm.rs:187` 解析失敗時送 `null`，`null|items` 一樣會壞）；取消時每個沒回應的 call 回「已中斷」；最後一輪總結重述問題。
  - 進度（2026-10-15）：2、3 由 Codex 寫完、已併進工作區（rig 0.44 只開 `reqwest`、`rustls`；`Model::call` / `Model::stream`；OpenAI / LM Studio 走 Chat Completions、`OptionalBearer`，Ollama 走 rig 的 `OLLAMA` 方言；Anthropic 只送 rig 目錄裡的最大輸出；新檔 `agent_turn.rs`、`tool_arguments.rs`）。審查後要一次修的：參數正規化太重（十進位精確比對、自寫深度上限都拿掉，只留去一層字串、去空白對 key、拒絕重複 key、無損的簡單轉換）；取消時把未回應的 call 寫成「已中斷」進 journal 沒人讀，拿掉；`agent_turn.rs` 用 `#[path]` 掛在 harness 下，改成正常的模組。
  - rig 0.44 在自己的 Cargo.toml 開了 `serde_json` 的 `preserve_order` 與 `float_roundtrip`，整個 workspace 跟著開：`Value` / `Map` 改成照插入順序輸出。審計（2026-10-15）：會影響存檔的五處（造訪指紋、瀏覽器 schema 指紋、原生資料列與 Takeout 證據的 JSON）都在產生處遞迴排序，位元組與舊版相同（造訪指紋的黃金值沒變）；其他雜湊都用 `format!` 或固定欄位的 struct。要做：五處排序收成一個共用的「規範 JSON」函數；Takeout 的排序移到空網址提早返回之後；用匯入 benchmark 量 14.4M 時的代價。理論上的小風險：`float_roundtrip` 讓 17 位有效數字的浮點數解析得更準，這種 Takeout 記錄重新匯入會多一筆來源證據；已知的 Takeout 格式只有字串與整數，記在 `same-visit-across-sources.md` 就好。
  - [x] 4. E2E：假的 LLM 服務在串流中途回錯誤、回半截參數、回字串參數，都不執行，下一輪模型看得到問題與錯誤；再用真模型跑「總結一下這週」。（2026-10-15 已寫：`ask-agent.spec` 的「a turn that breaks off…」，`fake-model.ts` 加了 `breakOff`、原樣送出的參數、`finishReason`；`ask-agent.spec` 的第一條改成不帶採樣參數與 `max_tokens`。2026-10-15 過：跑的時候發現 rig 把連著的兩則使用者訊息併成一則、中間不留空，重試說明黏在問題後面像是使用者寫的，改成前面空一行。）
  - [x] 5. 文檔、CHANGELOG。

- [x] **WORK-AI-EMBED-INAPP** — 內建 embedding：查詢路徑、送去的文字、把 transformer 模型加回來（用戶 2026-10-15）
  - 讀先：`docs/features/intelligence.md`、`docs/plan/program/ai-redesign-2026/05-embedding-retrieval-revision.md`、`docs/plan/test-audit-2026-10/candle-removal.md`、`docs/architecture/tech-stack.md`、`docs/architecture/native-dependency-management.md`。
  - [x] 1. 內建模型的語義搜索（2026-10-15 讀碼找到，還沒重現；隨 `WORK-AI-INDEX-CONTROL` 修了：查詢走 in-app 引擎、模型只載一次。E2E 沒有：內建模型要下載 531 MB，E2E 不下載）：建索引走 static（`embedding_engine.rs:24`），查詢的 `embed_query`（`provider.rs:589`）沒有 static 分支，把 `static:in-app/embeddings` 當網址送 HTTP，錯誤一路 `?` 上去，整個搜索失敗（`search_ranking.rs:76`）。static 的 E2E 只測吞吐與向量對齊。先用 E2E 證明，再修。
  - [x] 2. 送去 embedding 的文字：開頭固定的 `Profile:`、`Visited at:`、URL 等欄位，加上正文裡的 CSS / JS 碎片（LM Studio 日誌看得到），都會稀釋語義，對平均 token 向量的靜態模型最傷。查詢前綴（Qwen3-Embedding、EmbeddingGemma 要求）沒加：`role` 在外部服務那條路什麼都不做。改了要重建索引。2026-10-15 做完（Codex 寫後端、審查後併入）：送頁面本身的文字（標題、網站與網址字詞、可讀標題與摘要、正文），正文抽取略過 `script` / `style` 等；依模型家族加查詢與文件前綴，查詢只在 `embed_query` 加一次；向量檔頭記 `embeddedText`，舊格式索引照常服務與更新、標成 `textFormat` 並提供重建，不動 fingerprint 也不改 schema（[embedding-text.md](../architecture/embedding-text.md)）。E2E：`semantic-index.spec` 第二個測試。順手修了：建置在離開 Settings → AI 之後才結束時，History 一直拿舊 snapshot、語意搜尋按鈕停用（E2E 等了十分鐘）；佇列處理完索引工作會發 `pathkeep://ai-index-job-ended`，app 不論在哪個畫面都重讀狀態。重建同模型會先清空索引另記 `WORK-INDEX-REBUILD-SWAP`。
  - [x] 3. 2026-10-09 刪掉的 candle Qwen3 與 Metal 層（`847c6209`）：用戶 2026-10-15 更正，當時說的是檢查死代碼，有保留價值就補上 UI，不是刪。內建模型很重要：embedding 模型不能隨便換，內建的完整度與一體性好得多。先 benchmark：Qwen3-Embedding-0.6B、EmbeddingGemma 2（2026-10-06 發布，Apache-2.0，文字部分約 270M）與 static，在這台 Mac（Metal）與 4 核 CPU 級機器上，用去掉雜訊後的短文字，量速度，也在真實資料副本上量檢索品質。照結果寫 trade-off，再決定 in-app transformer 層怎麼回來（UI、漸進建置的順序）。內建靜態模型現在整份留在記憶體（約 512 MB，`embedding_static/cache.rs`），8 GB 的機器上太重：改成 mmap safetensors，只讀查詢用到的列。候選 runtime 與量什麼見 `docs/architecture/research/2026-10-inapp-embedding-runtimes.md`（2026-10-15 調查：EG2 目前只有 llama.cpp master 跑得動，candle 要另寫模型；Qwen3-Embedding 在 candle 已有模型，candle main 修了量化 matmul 的慢處）。
    - 2026-10-16 進度：static 矩陣改成 mmap（Codex 寫、審查後併入），實體記憶體 1,596 → 618 MiB、速度不變；下載改成驗證暫存檔後原子替換（原本會截斷正在映射的檔案）。剩下的 578 MiB 是 `tokenizers` Unigram 字典樹（每個節點一個 HashMap，0.23.2 一樣）：改用自己的 Unigram（同樣的切分，字典放在一條排序好的位元組陣列；Codex 寫、審查時補上 byte fallback），footprint 618 → 73–76 MiB，速度中位數 1,918 → 2,232 筆/秒，2,044 段文字的 token ID 與 offset 和 tokenizers 0.22.2 完全一致。真實歷史上的檢索品質量完了（研究文件「Retrieval quality on the user's own history」）：Qwen3-0.6B hit@10 0.729、EmbeddingGemma 2 0.712、static 0.589（舊文字 0.505）。llama.cpp master 在這台 M5 Max 上量了速度（研究文件「Measured on this Mac」）：Metal 640–810 筆/秒，CPU 4 執行緒 20–71 筆/秒。candle main 的 Qwen3 量完（研究文件「candle main against llama.cpp」）：Metal 慢 3.5 倍、CPU 慢 2.4 倍、記憶體 2–10 倍，而且 main 現在因為 `zip` 8.x 全被撤回而建置不了。trade-off 寫好：[inapp-transformer-embedding-tradeoff.md](../architecture/inapp-transformer-embedding-tradeoff.md)，Qwen3-Embedding-0.6B Q8_0 跑在 llama.cpp 上（建議走 vcpkg overlay port 加自己的綁定），建置中的索引和完成的舊索引一起搜、以 RRF 融合，所有建置改成由新到舊。**2026-10-16 用戶決定 C**：不內建推理引擎，in-app 只留靜態模型，contextual 模型走外部嵌入服務，10-09 的移除維持。介面寫明內建模型是靜態嵌入模型：非常快，但找意思相近的頁面不如一般的上下文嵌入模型（Settings 的標籤與說明、引導、History 的語意搜尋狀態，三語）。建置中一起搜與由新到舊對換外部模型一樣有用，但要推翻已定案文檔，另記 BACKLOG `WORK-INDEX-SEARCH-WHILE-BUILDING` 等用戶同意；內建模型啟動後第一次載入都重算 531 MB 雜湊，記 `WORK-STATIC-MODEL-LOAD-REHASH`。維度評估不需要了。
  - [x] 4. 文檔、CHANGELOG（2026-10-16）。

- [x] **WORK-EMBED-SWITCH-WARNING** — 換 embedding 模型前說清楚後果（用戶 2026-10-16）
  - 讀先：`docs/features/intelligence.md`、`docs/architecture/semantic-index-control.md`、`docs/design/ux-principles.md`（PME）。
  - 用戶 2026-10-16：「換 embedding 模型的時候，我們都應該有明確的警告才對」。原本在選單換模型沒有確認；畫面只說「完成前繼續用舊模型」，沒說新索引完成後舊的會刪、換回去要重建，沒說外部服務不在時語意搜尋就不能用（不會退回靜態模型），也沒說所選模型沒建完的索引不保留。
  - 2026-10-16 做完：選單換模型先開確認對話框（取消什麼都不變）；新增嵌入服務、改所選服務的模型時，存檔前在對話框列出同樣的後果；「建立索引」旁再說一次舊索引會刪；移除有索引的服務時說它的索引作廢。三語。只改前端，後端行為不變（`semantic-index-control.md`）。E2E：`semantic-index.spec` 第一個測試加上新增、改模型時的說明，建完後在選單換回內建模型：取消不變，確認後只換選擇，不建、不刪、不送；`ai-services.spec` 驗沒有完整索引時不說「繼續用」「會刪除」（`semanticIndex.serving` 沒有完整索引時是所選模型自己的未完成索引，TS 型別註解原本寫錯）。順手修了：比視窗高的對話框被切掉、按不到按鈕（視窗最小 760 px），對話框改成在視窗內捲動。

- [x] **WORK-SEMANTIC-PIPELINE** — 語意搜尋不再逐筆造訪、逐頁回查資料庫（2026-10-16 量 Turbovec / LEANN 時找到；用戶 2026-10-17 說做；同日完成）
  - 讀先：`docs/architecture/research/2026-10-vector-search.md`、`docs/architecture/search.md`、`docs/architecture/semantic-index-control.md`、`docs/features/intelligence.md` §1。
  - 結果（M5 Max，`semantic_stage_bench`）：26 萬次造訪 1,145 → 130 ms，100 萬次 5,200 → 500 ms；20 組查詢第一頁與總數都和公開入口一致。剩下的大頭是範圍串流（100 萬次 385 ms，跟造訪數成正比），見 BACKLOG `WORK-SEMANTIC-VISIT-SIDECAR`。

- [x] **WORK-INDEX-REBUILD-SWAP** — 重建同一個模型的索引時，先建新的、完成才換掉舊的（2026-10-15 做 `WORK-AI-EMBED-INAPP` 第 2 項時找到）
  - 換模型時，搜尋一直用上一個完整索引，直到新的建完；但「重建搜尋索引」與舊格式索引的「重建索引」是同一組服務 + 模型，`create_stamped` 一開始就清空 `.pkvec`，建置期間語意搜尋只找得到已重建的部分。14.4M 造訪、外部服務時，這段可能很長。
  - 要做：重建寫到另一份檔案（或同名加世代），完成後原子替換並刪舊的；中斷時舊索引照常服務。E2E：重建途中暫停，語意搜尋仍找得到還沒重建到的頁面。
  - 2026-10-25 進度：實作在分支 `feat/index-rebuild-swap`（commit `db6a8405`，worktree `pathkeep-wt-swap`），沒有合進來。完整重建寫到 `derived/vectors/rebuild/` 的複本，完成才換上、刪舊的；中斷、取消、當機都留著舊的服務；開 archive 時清掉沒完成的複本。Rust 測試與一條新的 E2E（重建暫停時搜尋仍找得到還沒讀到的頁）在分支上過了。沒合的原因：Codex 審查提了五點（換上時一次查詢讀到新舊混合的檔、換上失敗卻回報成功並可能刪掉還在用的舊索引、當機後把已取消的重建換上、復原時用現在的水位線、E2E 的斷言關鍵字也能過），都要逐條驗證再修，當晚來不及在 gate 前做完；先留在分支，收尾時處理（審查全文在 CHANGELOG 同日）。
  - 2026-10-25 驗證 Codex 對分支的五點（讀分支的程式碼，沒有跑）：
    1. 換上時一次查詢讀到新舊混合的檔（`query_semantic` 先開舊的 int8 plane、等嵌入服務，之後才讀 map）：成立，但只影響跨過換上那一刻的單一查詢，下一次就對了；修法是一次讀進同一代的所有檔（plane 與 map 一起 pin）。
    2. 換上失敗只印出、工作照樣回報成功（`backfill.rs` 的 `committed.publish` 錯誤只 `eprintln!`），之後 `forget_unconfigured_indexes` 可能把還在用的上一個模型的索引忘掉：成立；Windows 上覆蓋被 map 住的檔會失敗，所以在那裡是走得到的。這是合併前一定要修的：換上成功才記成功，或失敗時不忘掉其他索引。
    3. 當機落在「停止已贏、複本還沒撤回」之間時，重開會把已取消的重建換上（settle 不看工作是否已取消）：成立，但換上的是建完的完整索引，不會掉資料；修法是 settle 照 ledger 的 stop 決定換上或撤回。
    4. 復原已 commit 的複本時，用的是現在的水位線而不是複本建到的水位線，之後新進的造訪會被當成已涵蓋、增量更新跳過它們：成立（窄的時窗：commit 後當機，重開前又有備份）；修法是 manifest 記下複本的水位線與時間，復原時用它。
    5. 新 E2E 的斷言用 `NEW_PAGE` 的字，關鍵字比對也能過：成立；要改成只有語意才找得到的頁，或斷言 match reason 是 semantic。
  - 2026-10-25 合併前修了第 2、4 點（各有一條先失敗後通過的 Rust 測試，在 `tests_native/indexing/rebuild.rs`）：
    - 第 2 點：有完整的複本在等換上時，`forget_unconfigured_indexes` 一個都不忘（`rebuild::waiting_to_publish`）；換上失敗照舊由每次 settle 重試、記成工作的 cleanup 警告。沒有改成「換上成功才記成功」：那樣停止贏過成功時，已換上的索引會被記成未完成。
    - 第 4 點：commit 時把建置開始時的水位線寫進 manifest，回來找到已 commit 複本的工作記下它；之間的備份讓索引照樣顯示過期（`Watermark`），下一次更新讀進新造訪。原本的說法「增量更新跳過它們」誇大了：水位線只決定索引是否顯示過期，造訪不會永遠漏掉，但下一次備份前不會更新。
    - 第 5 點也修了：重建暫停時與換上之後，E2E 用 `search_ai_history` 確認那一頁是語意找到的（`matchReason` 含 `semantic`），不只是全文。
    - 第 2 點的另一半沒修，寫在 BACKLOG：換上失敗時工作仍顯示成功，Settings 在重試成功前說索引已完成。第 1、3 點不擋合併，也在 `WORK-INDEX-REBUILD-SWAP-FOLLOWUPS`。
    - 合併進分支 `feat/2026-10-25-search-and-index`，commit「fix(ai): build a full rebuild beside the index search reads」。

- [x] **WORK-QUIT-DURING-WORK** — 關掉視窗就結束 app，正在跑的匯出、匯入直接中斷，沒有任何提示（2026-10-16 gate 的 E2E 找到；2026-10-25 完成）
  - 選單列圖示關著時，關掉主視窗就是結束 app。2026-10-16 跑 `move.spec` 時有人點了測試視窗的關閉鈕：系統 log 在 07:07:01.685 記到 `windowShouldClose`，35 ms 後程序結束，進行了 40 秒的 `export_app_data` 沒有回應，畫面上只看到「could not reach the local desktop bridge」。檔案沒有寫壞（先寫暫存檔再換），只是工作白做，使用者也不知道。
  - 要做：有匯出、匯入、備份或維護在跑時，關視窗或 ⌘Q 先說正在做什麼、要不要等它做完；背景工作佇列（建索引等）能續跑的就照常結束。E2E：匯出途中送出關閉，看到提示、選等待後匯出完成。
  - 2026-10-25 做完（agent 在 worktree 做，Codex 審查後修）：vault-worker 記著使用者開始、正在等的工作（`foreground_work.rs`：備份、匯出、匯入、搬家、還原、釋放空間、升級、改密碼、改加密、刪除全部、復原 / 還原匯入），關視窗（選單列圖示關著時）或 ⌘Q 時先問：等做完再結束、現在結束（說會怎樣）、不結束。排程備份與背景佇列不問。macOS 的 ⌘Q 換成 PathKeep 自己的項目（AppKit 的 terminate: 攔不住）；Dock 的結束、登出、關機照舊立刻結束，不拖住系統。審查後修：等做完要等到存檔裝好、鑰匙存好（不只是複製完）；復原 / 還原匯入也列進去；提示先訂閱再讀目前的問題。E2E `quit-during-work.spec`（restart 專案）：匯出中關視窗、不結束時匯出照樣做完；第二次選等做完，檔案完整寫好才結束、launcher 再開回來。沒做：更新後重開（`RESTART_EXIT_CODE`）不攔、macOS 選單的「Quit PathKeep」只有英文（BACKLOG `WORK-QUIT-FOLLOWUPS`）。

- [x] **WORK-SEARCH-SORT-AND-BUILDER** — History 的搜尋可以選排序，進階搜尋不用記語法（用戶 2026-10-25）
  - 用戶 2026-10-25：「搜索歷史紀錄的時候，應該要有不同排序方式，比如相關度優先，時間排序優先等等。另外，正則搜索技巧，應該要設計一個二級菜單或是某種別的交互模式，用戶可以和 UI 交互來做高級搜索，不用背正則表達式。」
  - 讀先：`docs/architecture/search.md`、`docs/features/recall.md` §0、`docs/design/screens-and-nav.md`（History）、`docs/design/ui-review-guardrails.md` §8。
  - 排序：搜尋時篩選列右邊的選單，寫在 URL `sort`。後端本來就支援最相關、最新、最早，前端原本寫死（全文最相關、regex 最新）；「最常瀏覽」是新的（後端 `sort: "visits"`：範圍內的瀏覽次數，全文與 regex 都有，見 `search.md`）。Regex 沒有「最相關」，語意搜尋只依意思排序（它的日期排序其實是關鍵字結果）；選單照樣列出、不能選，並說明原因。選的排序在支援它的方式之間保留。
  - 進階搜尋：搜尋框裡的滑桿圖示，兩個分頁。「關鍵字」照 Google 進階搜尋的欄位；「樣式」把 regex 拆成一段一段（這段文字、其中之一、一串數字…），附四個範例。下方即時顯示會搜尋的字串，按「搜尋」填進搜尋框並切換方式（`words-query.ts`、`regex-pieces.ts`、`search-builder.tsx`）。
  - `OR` 改成和 Google 一樣，只連兩邊的字或片語，其他照 AND（用戶同日：「不用管文檔」，同意推翻原本「OR 把整串字切成兩組」的決定）。`search/query.rs`；`search.md`、`recall.md` 照改。
  - 順手做了 BACKLOG `WORK-HISTORY-SEARCH-NOTES` 的前端：語意搜尋回的提示（上一個模型、索引是空的、連不上服務…）在結果上方說一句，連到 Settings → AI。
  - E2E `search-builder.spec`（read）：排序依第一次 / 最近一次瀏覽，URL 保留、重新整理、切到 regex 都還在；關鍵字分頁的 all + any + none 照 Google 的讀法找到的頁（照整串切兩組的讀法會多出只有 smol 的頁）；樣式分頁兩個範例與一段一段組出的 regex 找到的頁都和 fixture 一致。Rust：`search::tests` 加三個 OR 的語料案例。

- [x] **WORK-EMBED-USES** — embedding 不只用在搜索（用戶 2026-10-15；2026-10-17 結束，剩下的候選移到 BACKLOG `WORK-SEARCH-NEAR-DUPLICATES`、`WORK-SESSION-TITLE-SEARCHES`、`WORK-DECISION-MODELS`）
  - 讀先：`docs/features/intelligence.md`、`docs/plan/program/ai-redesign-2026/05-embedding-retrieval-revision.md`、`docs/architecture/semantic-index-control.md`、`docs/architecture/search.md`、`docs/architecture/research/2026-10-topics-of-a-period.md`（item 1）；item 3 加讀 `docs/architecture/research/2026-10-related-pages.md`。
  - 前提：每次語義搜索把全部向量掃一遍（`vector_index.rs` 對 map 起來的 int8 plane 完整計分）。每多一個用途就多一次全掃，14.4M 時要先確定代價（先量）。2026-10-16 量完：[2026-10-vector-search.md](../architecture/research/2026-10-vector-search.md)；一次全掃在 14.4M × 256 單執行緒只要 12–82 ms（Turbovec / 連續 int8，M5 Max 上量的，目標機會慢），慢的是搜尋流程本身；2026-10-17 `WORK-SEMANTIC-PIPELINE` 已改掉逐筆回查，剩下範圍串流（BACKLOG `WORK-SEMANTIC-VISIT-SIDECAR`）。
  - 候選，按價值：給 Ask 的每週 / 每月主題聚類（「總結一下這週」要的就是這個，`intelligence_report` 只有數字）；洞察的主題時間線（聚類 + 最有代表性的標題命名，不需要 LLM）；頁面詳情的相關頁面與重新浮現；session 標題選語義上最居中的頁；搜索結果合併近似重複（同一篇文章的不同網址、AMP、鏡像）；用戶自訂類別的零樣本分類。
  - 核心功能不以有 embedding 為前提（AGENTS.md 第 4 條），這些是有 embedding 時才有的功能。
  - 第 1 項完成（2026-10-17）：Ask 的 `intelligence_report` `topics`，量測見 [2026-10-topics-of-a-period.md](../architecture/research/2026-10-topics-of-a-period.md)。其餘候選還沒做。
  - 第 2 項（洞察的主題時間線）：不做（用戶 2026-10-17）。用戶的六個月真實數據跑出來，靜態模型的大主題都是單一網站，Qwen3 找得到跨網站的事但也會按名字錯合；不用 LLM 的主題名讀不懂；每月前 8 個主題只占 24–38 % 的造訪。量測見 [2026-10-topics-of-a-period.md](../architecture/research/2026-10-topics-of-a-period.md)「Six real months」。
  - 第 3 項完成（2026-10-17）：History 詳情的「相關頁面」，用索引裡已有的向量，不呼叫 embedding 服務。規則與量測見 [2026-10-related-pages.md](../architecture/research/2026-10-related-pages.md)。
  - 搜尋詞按意思分組（用戶 2026-10-17 選了三處都做）：Ask 的 `intelligence_report` `report="searches"`、搜尋 drill-in 的「相似搜尋」與 Insights 的「查過的事」卡完成（2026-10-17）。量測見 [2026-10-search-groups.md](../architecture/research/2026-10-search-groups.md)。決策模型等磁碟空間（BACKLOG `WORK-DECISION-MODELS`）。
  - 剩下的候選（2026-10-17 看過真實數據後）：搜尋結果合併近似重複（同一篇的不同網址、AMP、鏡像；相關頁面的標題折疊規則可以沿用）；session 標題不用語意上最居中的頁（真實數據裡居中頁常是「ChatGPT」「Files」這類只有網站名的標題），session 裡有搜尋時改用搜尋詞；用戶自訂類別的零樣本分類併入 `WORK-DECISION-MODELS`（embedding 做不準）。

- [x] **WORK-ASK-WEEKDAYS** — 工具結果的時間加上星期（2026-10-15 真模型實測看到；2026-10-17 完成，先於 `WORK-EMBED-USES` 做，因為它直接影響「總結一下這週」）
  - 讀先：`docs/features/intelligence.md`（Ask 與工具）、`docs/architecture/insights-time-zone.md`。
  - qwen3.8-27b-splash 回答「總結一下這週」時把 10/15 說成週五（其實週四）。工具結果的本地時間只有 `YYYY-MM-DD HH:MM`（`format_local_ms`），星期得模型自己推；系統提示只給了今天的星期。跟「不要讓模型換算 epoch」同一類：在主機上算好，日期旁寫星期（照使用者的語言或固定英文，選一種寫進文檔）。

> `WORK-V03-PAPER-REDESIGN-A`（Paper 風格前端重建）被本次 redesign 取代，不再繼續。
