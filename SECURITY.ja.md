<!--
SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
SPDX-License-Identifier: AGPL-3.0-or-later

このファイルは SECURITY.md の日本語版で，MUTOS の一部です．SPDX の行は，著作権者とライセンス（GNU Affero General Public License バージョン 3 またはそれ以降のバージョン，LICENSES/AGPL-3.0-or-later.txt）を，REUSE 仕様に沿った機械可読な形式で示しています．
-->

# セキュリティポリシー

[English](SECURITY.md) | 日本語

脆弱性は，公開の Issue ではなく，非公開で報告してください．脆弱性とは，MUTOS をクラッシュさせたり，読んではいけないメモリを読ませたりするプロジェクトやオーディオのような，悪用できるおそれのある不具合のことです．

MUTOS にはまだリリースがないので，`main` の最新のコミットについての報告が最も役に立ちます．

## 報告の方法

2 つの方法があります．都合のよいほうを使ってください．

| | メール | GitHub |
| --- | --- | --- |
| 送り先 | [yumasansansan@gmail.com](mailto:yumasansansan@gmail.com)（Yuma Kakei） | [Report a vulnerability](https://github.com/yumakakei/mutos/security/advisories/new) |
| 必要なもの | メールを暗号化するための OpenPGP と，ご自身の鍵 | GitHub のアカウント |
| 読める人 | 暗号化すれば，Yuma Kakei だけ | 報告者，Yuma Kakei，その報告に招かれた人．GitHub のサーバーに保存されます |

深刻な脆弱性は，できるだけ暗号化したメールで送ってください．

### 暗号化に使う鍵

OpenPGP 鍵のフィンガープリントは `6BA5 7BD3 DF9F A0AC 0975 B1FB A87C 68D2 712A E478` です．鍵は，次のどこからでも入手できます．使う前に，フィンガープリントを照合してください．

- [yumakakei.jp](https://yumakakei.jp/.well-known/pgp-key.txt)
- [keys.openpgp.org](https://keys.openpgp.org/search?q=6BA57BD3DF9FA0AC0975B1FBA87C68D2712AE478)
- [keyserver.ubuntu.com](https://keyserver.ubuntu.com/pks/lookup?search=0x6BA57BD3DF9FA0AC0975B1FBA87C68D2712AE478&fingerprint=on&op=index)
- [keyoxide.org](https://keyoxide.org/6BA57BD3DF9FA0AC0975B1FBA87C68D2712AE478)．鍵の持ち主が，GitHub のアカウント `yumakakei` と yumakakei.jp の持ち主と同じであることも確かめられます

### ご自身の鍵

暗号化したメールを送るときは，ご自身の OpenPGP の公開鍵の入手先（URL や，鍵サーバーにある鍵のフィンガープリント）も書いてください．公開鍵を添付してもかまいません．公開鍵がないと，返事を暗号化して送れません．

## 書いてほしいこと

日本語か英語で書いてください．次のことがあると助かります．

- コミット，OS，プロセッサー
- 何が起きるか，攻撃者がそれで何をできるか
- 再現の手順，または再現するファイル
- 謝辞に名前を載せてよければ，その名前

## 報告の後

返事は，報告と同じ方法で送ります．暗号化された報告には，暗号化して返します．修正が公開されるまで，詳しい内容は公開しないでください．修正は，GitHub のセキュリティアドバイザリーとともに公開します．
