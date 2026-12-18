# 金鑰生成與 OpenSSL PKCS#8 格式

P0 只支援 **Ed25519** 金鑰，私鑰僅能以 **PKCS#8 v1 加密 PEM**（`ENCRYPTED PRIVATE KEY`）存在。公開地址是 32-byte Ed25519 公鑰的 canonical Base58，與 `WalletAddress` 相容。下列命令只示範操作方式；請以占位符取代路徑與公鑰，**不要把任何真實金鑰或 passphrase 寫入 repo、args、env、log、fixture 或 shell history**。

## 產生加密金鑰（OpenSSL CLI 只作金鑰管理）

在只有自己可讀寫的目錄（0700）內操作。建議讓 OpenSSL 從終端互動提示 passphrase（不要用 `-pass pass:<字串>`，避免 passphrase 進入 argv 或歷史紀錄）：

```sh
umask 077
mkdir -p "$HOME/.kamino-signer"
chmod 700 "$HOME/.kamino-signer"
openssl genpkey -algorithm ED25519 -aes-256-cbc \
  -out "$HOME/.kamino-signer/key.pem"
chmod 600 "$HOME/.kamino-signer/key.pem"
```

- 這個單一步驟直接產生加密 PKCS#8 PEM，不先把明文私鑰寫到磁碟。
- 本機 OpenSSL 4.1.1 實測輸出為 PBES2 + PBKDF2-HMAC-SHA256 + AES-256-CBC，預設 PBKDF2 iteration 為 OpenSSL 預設值（例如 2048）；若需要較高 iteration，可在可信環境用 `openssl pkcs8 -topk8 -v2 aes-256-cbc -v2prf hmacWithSHA256 -iter <n>` 重新加密（同樣以互動提示或受保護的 passphrase 來源，不要把 passphrase 放在 argv）。
- 也可用 `-scrypt` 等 OpenSSL 支援的 PKCS#8 v2 加密；P0 解密由 OpenSSL EVP 處理，不自行實作 KDF。
- 金鑰產生後不要備份到版本庫或雲端明文目錄；輪替時以新檔原子替換，舊金鑰自行銷毀。P0 不提供 `kamino-signer init` 子命令或明文 keypair 匯入流程（用 OpenSSL 產生即可）；架構文件所提「由 `kamino-signer init` 或使用者用 OpenSSL 生成」在 P0 採後者。

## 取得公鑰並轉成 Base58

Signer Host 需要設定的公開金鑰 `--public-key <base58>`。先以 OpenSSL 匯出 SPKI DER；最後 32 bytes 即 Ed25519 raw public key：

```sh
openssl pkey -in "$HOME/.kamino-signer/key.pem" -pubout -outform DER \
  -out "$HOME/.kamino-signer/key.pub.der"
```

接著以任何可信工具把 DER 最後 32 bytes 做 Base58 編碼（不要在公開日誌貼出私鑰；公鑰是公開資料）。例如純 Python 片段：

```python
import sys
ALPH = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz"
raw = open(sys.argv[1], "rb").read()[-32:]
n = int.from_bytes(raw, "big")
out = ""
while n:
    n, r = divmod(n, 58)
    out = ALPH[r] + out
pad = 0
for b in raw:
    if b == 0:
        pad += 1
    else:
        break
print("1" * pad + out)
```

```sh
python3 pubkey_to_base58.py "$HOME/.kamino-signer/key.pub.der"
```

`key.pub.der` 只有公鑰，可保留；`key.pem` 必須維持 0600 且父目錄 0700。也可把公鑰直接寫入 Signer Host 的私有設定。

## P0 接受的格式與限制

`plugins/openssl-signer` 在解鎖時檢查：

- 檔案必須存在、為 regular file（拒絕 symlink）、owner 為 Signer Host 有效 UID、權限不得有 group/other 位元（實務上使用 0600）；父目錄必須是同 owner、非 symlink、無 group/other 位元（0700）。金鑰路徑必須是絕對路徑，不能含 NUL；上限 64 KiB。
- 內容必須是**恰好一個** PEM block，標頭為 `-----BEGIN ENCRYPTED PRIVATE KEY-----`、結尾為 `-----END ENCRYPTED PRIVATE KEY-----`；拒絕未加密的 `BEGIN PRIVATE KEY`、多個 PEM block、traditional PEM、`Proc-Type`／`DEK-Info` legacy header、非 UTF-8／非 PEM／壞 Base64／損毀檔案。
- 解密後金鑰必須是 Ed25519；RSA、X25519 或其他金鑰類型一律 `KeyUnreadable`。
- 解密後的公鑰必須等於 Signer Host 設定的 `--public-key`，否則 `SignerIdentityMismatch` 並保持 `Locked`。
- P0 不額外強制 PBKDF2 iteration 下限或特定 KDF 參數；安全性依賴你使用的 OpenSSL 加密參數與強 passphrase。請使用現代 PBES2（AES-256-CBC／scrypt）與足夠強的 passphrase，避免 legacy 加密。
- passphrase 長度上限 1,024 bytes，不可為空、不可含 NUL；解密錯誤只回固定 `WrongPassphrase` 或 `KeyUnreadable`，不回顯 OpenSSL stderr 細節。

## 不要放在 repo 的東西

- 任何 `.pem`／`.key`／金鑰庫／Solana keypair `id.json` 或其他明文私鑰。
- 任何真實 passphrase、`.env`、shell script 內的 passphrase 字面值。
- 測試只可在執行時於私有暫存目錄動態產生臨時金鑰與丟棄式 passphrase，測試結束刪除；邊界測試會掃描 repo 拒絕真實私鑰／keypair 形狀。
