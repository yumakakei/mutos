<!--
SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
SPDX-License-Identifier: AGPL-3.0-or-later

This file is part of MUTOS. The SPDX lines name its copyright holder and its license, in the machine-readable form of the REUSE specification: the GNU Affero General Public License, version 3 or any later version (LICENSES/AGPL-3.0-or-later.txt).
-->

# Security policy

English | [日本語](SECURITY.ja.md)

Please report a vulnerability privately, not in a public issue. A vulnerability is a fault that could be exploited, such as a project or a piece of audio that makes MUTOS crash or read memory that it should not.

MUTOS has no release yet, so reports on the latest commit of `main` help most.

## How to report

There are two ways. Use whichever suits you.

| | Mail | GitHub |
| --- | --- | --- |
| Where | [yumasansansan@gmail.com](mailto:yumasansansan@gmail.com) (Yuma Kakei) | [Report a vulnerability](https://github.com/yumakakei/mutos/security/advisories/new) |
| What you need | OpenPGP, to encrypt the mail, and a key of your own | A GitHub account |
| Who can read it | Yuma Kakei alone, if it is encrypted | You, Yuma Kakei and those invited to the report, and it is kept on GitHub's servers |

For a serious vulnerability, encrypted mail is preferred.

### The key to encrypt with

The fingerprint of the OpenPGP key is `6BA5 7BD3 DF9F A0AC 0975 B1FB A87C 68D2 712A E478`. The key is available from any of these. Please compare the fingerprint before you use it.

- [yumakakei.jp](https://yumakakei.jp/.well-known/pgp-key.txt)
- [keys.openpgp.org](https://keys.openpgp.org/search?q=6BA57BD3DF9FA0AC0975B1FBA87C68D2712AE478)
- [keyserver.ubuntu.com](https://keyserver.ubuntu.com/pks/lookup?search=0x6BA57BD3DF9FA0AC0975B1FBA87C68D2712AE478&fingerprint=on&op=index)
- [keyoxide.org](https://keyoxide.org/6BA57BD3DF9FA0AC0975B1FBA87C68D2712AE478), which also shows that the key belongs to the owner of the GitHub account `yumakakei` and of yumakakei.jp

### Your own key

When you send encrypted mail, please also say where your own OpenPGP public key can be found, by a URL or by its fingerprint on a key server, or attach the key. Without it, the answer cannot be encrypted.

## What to write

Please write in English or in Japanese. These help most:

- the commit, the operating system and the processor;
- what happens, and what an attacker could do with it;
- the steps that lead to it, or a file that shows it;
- the name to credit you by, if you wish to be credited.

## After the report

The answer comes the same way as the report, and is encrypted if the report was. Please keep the details private until the fix is public. The fix is then published with a security advisory on GitHub.
