# 修訂紀錄（append-only）

- 2026-12-25：建立計劃包，產品規劃司需求定稿（R1–R16、D1–D4）；主任按董事長原話將 D1–D4 暫按建議（B/A/A/A）交架構設計司，待董事長批准計劃時定案。
- 2026-12-25T11:52:45Z：架構設計司交付 architecture.md 與 tasks.md（T01–T20）；主任核對 R1–R16 雙向覆蓋後升 stage 為 architecture-ready。範圍：沿用 deposit/withdraw-collateral，新增 repay/borrow；預設只模擬，--execute --confirm-digest 唯一送出路徑；預設公開 mainnet RPC；D1–D4 仍待董事長批准時定案（暫按 B/A/A/A）。
- 2026-12-25T11:55:24Z — 董事長：批准計劃及全部建議（D1 B 開放明示 --execute 真主網送出但預設只模擬；D2 A 新 --execute --confirm-digest 語法、舊 TTY／單 digest 失效；D3 A 允許首借新 reserve；D4 A 定額還款）。stage → approved，開始按 T01 起逐步實作。
