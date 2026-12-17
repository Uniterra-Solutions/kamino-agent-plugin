---
plan_id: 20261217T1514Z-wallet-positions
title: CLI 錢包地址綁定與 Kamino 借貸持倉查詢
stage: draft
requirements_owner: 產品規劃司司長
architecture_owner: 架構設計司司長
implementation_owner: 軟件開發司司長
created_at: 2026-12-17T15:14:04Z
updated_at: 2026-12-17T15:18:17Z
supersedes: null
---

# CLI 錢包地址綁定與 Kamino 借貸持倉查詢

使用者在 CLI 綁定一次公開地址，之後即可直接查詢 Kamino 各市場的存借明細，並核對查詢是否完整。本輪僅驗收 CLI，Agent Skill 不在交付範圍內。

[第一階段產品需求與驗收案例](requirements.md) 涵蓋 R1–R8。兩項範圍建議列於文末，尚待產品決策。本次工程工作限於引入 KLend 原始碼及初始化 Rust 工作區。
