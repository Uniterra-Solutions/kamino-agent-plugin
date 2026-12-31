# uniclaviger 全面搬遷重構｜修訂紀錄

## 2026-12-31T02:52:30Z — 董事長（主任轉錄）
- Changed: requirements R1 行為凍結新增例外——positions 查詢歸屬與完整 reconcile 對同一輸入語意不同，董事長裁定「將他們整合成同一功能，保留較完整那個」；tasks.md 新增 I11f 執行；I11f 可更新相關測試期望以反映此裁決，其餘 R1 凍結不變。
- Reason: item 486 董事長裁決（2026-12-31）：「將他們整合成同一功能，保留較完整那個」。
- Affects: I11a（兩個具名 projection）、I11f（新增，次序 I13a 後、I13b 前）；R1（例外）、R2、R6、R7、R8、R10。

## 2026-12-31T03:12:00Z — 董事長（主任轉錄）
- Changed: item 486 選定方案 A——以「完整 reconcile」為單一語意：query 路徑改用完整 reconcile 的語意（缺唯一鍵合成與 MissingUniqueKey、underlying borrow 過濾、其他錢包／網路靜默過濾、完整 catalog／issue 映射、issue 過濾、conflict canonical 去重排序、全物件 observation 排序）；AttributedDataset／SealReport 所需的 AttributedFieldApplicability 事實仍由單一語意資料導出；刪除 query projection 的獨有差異語意（explicit OwnerMismatch foreign issues／保留 incoming issue 順序／query-only 排序／ticket-only 帳戶適用性／incoming+detected conflict 各一筆／catalog 問題與 gap issues 分離）。R1 行為凍結為此裁決例外：query 對外輸出（issue codes／reasons／ordering／status 等）按單一語意改變，Host acceptance／contract_suite／wiring 及 query/reconcile 測試期望同步更新；非衝突斷言保留、不得刪測試。I11f 依此執行，完成後 I13b 繼續。
- Reason: 董事長 item 486 裁決（2026-12-31）：「以完整 reconcile 為單一語意（保留較多安全 gap，查詢輸出會變）」。
- Affects: I11f；R1（例外）、R2、R6、R7、R8、R10；I13b 起暫緩至 I11f 合併。

## 2026-12-31T04:18:00Z — 董事長（主任轉錄）
- Changed: 每個重構切片只需跑 tasks.md 該 T 的 Verify tests（以及必要的文件／AGENTS／maps 同步）；不再逐片加跑 workspace all-targets／doc／其他 crate 套件／fixture／plugin／KB validators／branch_map 等額外測試。workspace 全量測試（fmt/check/all-targets/doc＋validators／branch_map 等整合閘門）只在最後 I33 整合時跑。主任 review 每片亦只獨立重跑該 T 的 Verify tests；I33 獨立重跑全量閘門。
- Reason: 董事長指示：「每次重構只需要跑對應的verify tests。最後整合再跑workspace全量測試」。
- Affects: 所有 I 切片執行與 review 方式；I33 最終整合閘門不變。
