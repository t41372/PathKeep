# KDE 的 Wayland 上有兩套標題列（2026-11-27）

`WORK-WAYLAND-UNDECORATED` 的證據。

## 重現

在 boxd 的 Ubuntu 24.04 上，KWin（Plasma 5.27）當 Wayland 合成器，跑在 Xvfb 裡（`kwin_wayland --x11-display`）。app 用 `GDK_BACKEND=wayland` 以 Wayland client 開起來，用 `bun run dev:demo -- --first-run --fresh` 的合成資料，debug 版加 dev bridge。對照組是一個經 Xwayland 開的 xterm：KWin 一定會替 X11 視窗畫標題列，可以確認 KWin 的裝飾外掛（Breeze）有裝好、有在畫。

視窗大小從 KWin 自己的腳本讀（`workspace.clientList()` 的 `frameGeometry`），截圖拍整個 Xvfb 畫面。

## 結果

修之前（`before/start.png`）：PathKeep 上方有 KWin 畫的標題列（中間寫 PathKeep，右邊 ∨ ∧ ×），下面又是 app 自己的三顆按鈕。KWin 讀到的外框是 1480 × 996，比視窗多 36 px，就是那條標題列。

原因：視窗先帶著系統標題列建立，第一次顯示前才關掉。tao 只在建立時就沒有標題列的 Wayland 視窗上裝一個空的 GTK 標題列，擋住合成器自己畫的；建好之後才關的那條路只呼叫 `set_decorations(false)`，KWin 照樣畫。GNOME 的 mutter 本來就不替 Wayland 視窗畫標題列，所以 11-14 在 GNOME 上看不出來。

修法：非 macOS 的主視窗在建立前就設成沒有系統標題列（`src-tauri/src/lib.rs`），拿掉顯示前才關的那一步。取捨文件本來寫的就是 `decorations: false`。

修之後（`after/`）：

| 動作                   | KWin 讀到的外框                               |
| ---------------------- | --------------------------------------------- |
| 開起來                 | 1480 × 960，沒有 KWin 的標題列（`start.png`） |
| 按 app 的最大化        | 1800 × 1100，占滿整個輸出（`maximized.png`）  |
| 再按一次               | 回到 1480 × 960                               |
| 從右下角往外拖 80 × 60 | 1560 × 1020（`resized.png`）                  |

## GNOME 有沒有被改壞

同一台機器、同一個修好的執行檔，重跑 11-14 的 GNOME 46 檢查（`../2026-11-14-window-frame/linux-desktop/gnomecheck.sh`：新手引導、主畫面、App Lock 上的三顆按鈕、拖動、雙擊、縮放、關閉）。

- Wayland：每一行都跟 11-14 修好那次一樣。
- X11：只有從頂部拖動的位移不同，視窗跟著走 +60,+40，11-14 是 +120,+80。修之前的執行檔在同一台機器上跑出一模一樣的結果（`gnome/x11-before-fix.txt` 與 `gnome/x11-fixed.txt`），所以不是這次的改動。原因是 11-15 起按住移動超過 4 px 才開始拖（`WORK-DRAG-ON-MOVE`）：腳本第一下就把指標移了 60,40，拖動從那之後才開始。

結果在 `gnome/`：`wayland-fixed.txt`、`x11-fixed.txt`、`x11-before-fix.txt`。

## 腳本

`scripts/`：`kde-setup.sh` 裝套件並編譯，`kde-check.sh` 與 `kde-inner.sh` 跑一次檢查，`rebuild.sh` 修好後重編並對兩個執行檔各跑一次，`gnome-run.sh` 裝 GNOME Shell 並跑 GNOME 的檢查。
