# KLend 原始碼快照

[Kamino 官方 Borrow & Lend 文件](https://docs.kamino.com/build/developers/borrow/index)
將 [Kamino-Finance/klend](https://github.com/Kamino-Finance/klend) 列為智能合約倉庫。
本專案於 2026-12-17 匯入該倉庫的完整 Git 樹，保留原始檔案與權限，未包含 `.git`。

| 項目 | 固定值 |
| --- | --- |
| 標籤 | `release/v1.28.1` |
| Commit | [`c3258aaab68c1820fb0e34cab33d0d5e09ebf118`](https://github.com/Kamino-Finance/klend/commit/c3258aaab68c1820fb0e34cab33d0d5e09ebf118) |
| Git tree | `3026aa5aebc30162643f9221c19df49a9be38ff1` |

## 授權與版權

**Business Source License 1.1 (BUSL-1.1)，© 2025 StroudGlobal S.A.** 兩份授權的條件不同。

- [Kamino Lending 合約授權](klend/LICENSE) 沒有額外使用授權，現階段僅允許非生產使用。列明的轉換日期為 2027-11-17，轉換後採 GPL-2.0-or-later。[NOTICE](klend/NOTICE) 另載 Solana Labs 的 Token Lending 程式及 Apache-2.0 歸屬聲明。
- [klend-interface 授權](klend/libs/klend-interface/LICENSE) 額外允許應用程式依賴未修改的版本，禁止用於部署或營運另一借貸協議。列明的轉換日期為 2029-04-15，轉換後採 GPL-3.0-or-later。

各版本的實際轉換日取授權所列日期與該版本依此授權首次公開發行四週年之較早者。完整條款見各授權原文。

## 核驗與更新

在專案根目錄執行下列命令，核對上游標籤、提交、Git 樹、暫存區及磁碟上的檔案。成功時會印出 `OK`。

```sh
(
  set -eu
  tmp=$(mktemp -d)
  trap 'rm -rf "$tmp"' EXIT
  git init --bare -q "$tmp/upstream"
  git -C "$tmp/upstream" fetch --depth=1 --no-tags \
    https://github.com/Kamino-Finance/klend.git refs/tags/release/v1.28.1
  test "$(git -C "$tmp/upstream" rev-parse 'FETCH_HEAD^{commit}')" = c3258aaab68c1820fb0e34cab33d0d5e09ebf118
  tree=$(git -C "$tmp/upstream" rev-parse 'FETCH_HEAD^{tree}')
  test "$tree" = 3026aa5aebc30162643f9221c19df49a9be38ff1
  test "$(git write-tree --prefix=vendor/klend/)" = "$tree"
  git diff --exit-code -- vendor/klend
  git -C "$tmp/upstream" archive -o "$tmp/source.tar" FETCH_HEAD
  mkdir "$tmp/source"
  tar -xf "$tmp/source.tar" -C "$tmp/source"
  diff -r "$tmp/source" vendor/klend
  echo OK
)
```

更新時先核對官方標籤與完整提交，檢閱授權、版權聲明和檔案變更。
確認本機快照無未提交修改後，以新提交的 `git archive` 解至空目錄，整體替換 `vendor/klend/`，避免殘留舊檔。
更新本頁的日期、版本、雜湊與核驗命令，執行 `git add -f -A -- vendor/klend`，再通過以上核驗後單獨提交。
