# uniclaviger 全面搬遷重構｜修訂紀錄

## 2026-12-31T02:52:30Z — 董事長（主任轉錄）
- Changed: requirements R1 行為凍結新增例外——positions 查詢歸屬與完整 reconcile 對同一輸入語意不同，董事長裁定「將他們整合成同一功能，保留較完整那個」；tasks.md 新增 I11f 執行；I11f 可更新相關測試期望以反映此裁決，其餘 R1 凍結不變。
- Reason: item 486 董事長裁決（2026-12-31）：「將他們整合成同一功能，保留較完整那個」。
- Affects: I11a（兩個具名 projection）、I11f（新增，次序 I13a 後、I13b 前）；R1（例外）、R2、R6、R7、R8、R10。
