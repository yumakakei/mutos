<!--
SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
SPDX-License-Identifier: AGPL-3.0-or-later

このファイルは README.md の日本語版で，MUTOS の一部です．SPDX の行は，著作権者とライセンス（GNU Affero General Public License バージョン 3 またはそれ以降のバージョン，LICENSES/AGPL-3.0-or-later.txt）を，REUSE 仕様に沿った機械可読な形式で示しています．
-->

# MUTOS
開発中の DAW です．信号の流れを有向グラフとして直接編集して，音楽を作ります．画面の上にタイムラインを，下にトポロジー（グラフ）を表示します．MUTOS（**MU**sic **TO**pology **S**ystem）は，Linux，Windows，macOS に対応する予定です．

[English](README.md) | 日本語

## 目指すもの

- **グラフがすべての経路を表す．** 信号がどこから来てどこへ行くかは，すべてグラフのエッジ（ノードどうしをつなぐ線）で表します．隠れたセンドや，暗黙のアップミックスとダウンミックスはありません．ミキサーもノードの一つで，グループバス，ステム（パートごとの書き出し），モニター用のミックスなど，プロジェクトに必要なだけ置けます．グラフは時間とともに変わらず，ノート，オートメーション，テンポはタイムラインに置きます．
- **自由に設定できる．** リサンプラー（サンプルレートを変換する処理）のフィルターの長さや窓関数，パンの法則，ランプやバッファの長さなど，処理の振る舞いを決める数値と方式はすべて設定にし，それぞれの既定値を文書に記します．音に影響する設定は，プロジェクトに保存します．
- **いつも同じ結果を出す．** 同じビルドと同じプロジェクトからは，スレッドの実行のタイミングや，オーディオを区切るブロックの長さによらず，ビット単位で同じ出力が得られます．グラフの一部をバックグラウンドで前もって書き出しておけますが（プリレンダー），それを使った再生も，使わない再生とビット単位で一致します．
- **最後まで 64 ビット浮動小数点で処理する．** グラフの中のオーディオは 64 ビット浮動小数点です．デバイスの形式への量子化は MUTOS が自ら行い，MUTOS が作った整数のサンプルを，そのままデバイスへ届けます．
- **プラグインを分離する．** CLAP，VST3，AU のプラグインは，それぞれ別のプロセスで動かし，各 OS が提供するあらゆる手段で隔離します．プラグインがクラッシュしても，MUTOS は止まりません．
- **それぞれの OS になじむ．** Windows では WinUI，macOS では SwiftUI，Linux（Wayland）では Qt と KDE Frameworks を使い，各 OS のデザインガイドラインに従います．タイムラインとグラフは，キーボードだけでも操作できます．
- **将来は立体音響にも対応する．** チャンネルレイアウトを，決まった形式の一覧ではなくデータとして持ちます．そのため，将来は音を空間の任意の位置に置き，任意のスピーカー配置やヘッドホンに向けて出力できるようになります．

## 現状

計画（[docs/DESIGN.ja.md](docs/DESIGN.ja.md) §14）のマイルストーン M1，ノードが共有する計算部品の最初の段階を進めています．まだ音は出ません．

`mutos-kernels` には，4 つの部品が入りました．

- **合算：** 固定形の二分木による合算．すべてのミキサーが使います．
- **フーリエ変換：** 任意の長さの離散フーリエ変換．複素数と実数に対応します．
- **リサンプリング：** Kaiser 窓と楕円のハーフバンドの段を重ねた，2 のべき乗倍のリサンプリング．double-double で設計します．
- **IIR フィルター：** セクションのカスケードを，直接形 I，転置直接形 II，状態変数フィルターのいずれかで実行します．RBJ の Cookbook，Vicanek の整合の設計，任意の次数の Butterworth，Chebyshev，楕円，Bessel，Linkwitz–Riley の原型から設計できます．

どれも誤差の上界を持ち，その上界に収まることをテストで確かめ，プッシュのたびと 1 日に 1 回，libFuzzer でファズしています．

アセンブリのカーネルは，プロセッサーに合わせて実行時に選びます．ハーフバンドの段と IIR フィルターには AVX2，AVX-512，NEON 向けが，フーリエ変換には AVX2 と AVX-512 向けがあります．どの形を加えるかは，部品の時間を命令セットのレベルごとに測る `mutos-tools bench` で決めます．

ほかの 17 個のクレートはまだ空です．その周りに，lint とツールチェーンの設定と，Windows，Ubuntu（どちらも x86-64 と AArch64），macOS での CI があります．

| クレート | 実装する内容 | マイルストーン |
| --- | --- | --- |
| `mutos-kernels` | FFT，畳み込み，サンプルレートの変換，フィルターなど，ノードが共有する計算部品（portable な Rust 版とアセンブリ版） | M1 |
| `mutos-graph` | ノード，型を持つポートとエッジ，チャンネルレイアウトからなるグラフと，型と閉路の検査，遅延補正 | M2，M3 |
| `mutos-timeline` | レーン，拍と秒を有理数で表す時間，テンポマップからなるタイムライン | M2 |
| `mutos-project` | プロジェクトファイル（フォルダ形式と単一ファイル形式） | M2，M8 |
| `mutos-engine` | グラフのコンパイルと並列実行を担うエンジン | M3 |
| `mutos-mixer` | ミキサー（ステレオ，将来は立体音響） | M3 |
| `mutos-nodes` | 組み込みのノード | M3，M8 |
| `mutos-media` | 素材の読み込み（WAV と BW64，続いて FLAC と MP3） | M3，M8 |
| `mutos-tools` | UI のないツール（共有の部品のベンチマーク，プロジェクトのファイルへの書き出し，検査） | M1，M3 |
| `mutos-prerender` | バックグラウンドでのプリレンダー | M4 |
| `mutos-io` | オーディオデバイス（WASAPI，ASIO，Core Audio，PipeWire，ALSA） | M5 |
| `mutos-ipc` | プラグインをホストするプロセスとの通信 | M6 |
| `mutos-sandbox` | それらのプロセスの，OS ごとの隔離 | M6 |
| `mutos-plugin-host` | CLAP，VST3，AUv2 のプラグインをホストするプログラム | M6 |
| `mutos-canvas` | タイムラインとグラフのキャンバスのモデルと，そのアクセシビリティ | M7 |
| `mutos-capi` | フロントエンドが MUTOS を呼び出すための C インターフェース | M7 |
| `mutos-optim` | 数値最適化の部品 | 最初に使うノードとともに |
| `mutos-sys` | 手で宣言した OS の関数 | 必要に応じて |

## 設計

- [docs/DESIGN.ja.md](docs/DESIGN.ja.md)：原則，アーキテクチャ，データ形式，方針，マイルストーン．
- [docs/NODES.ja.md](docs/NODES.ja.md)：組み込みのノード．
- [docs/ALGORITHMS.ja.md](docs/ALGORITHMS.ja.md)：ノードが共有する計算部品と，その根拠となる文献．
- [docs/DEPENDENCIES.md](docs/DEPENDENCIES.md)：MUTOS が依存するもの，その理由，ライセンス，バージョン（英語のみ）．

設計の文書には，それぞれ英語版（[docs/DESIGN.md](docs/DESIGN.md) など）もあります．

## ビルドとテスト

Rust の最新の安定版と，Clang および LLD が必要です．リンクには，どの OS でも Clang と LLD を使います（`.cargo/config.toml`）．x86-64 向けのビルドは x86-64-v3（AVX2，FMA，BMI2）を，macOS 向けのビルドは Apple シリコンの macOS 27 以降を対象にしています．

```bash
cargo build --release --locked
```

```bash
bash ci/rust.sh
```

`cargo build --profile dist --locked` は，クレートをまたいだリンク時の最適化をかけて，配布するものと同じ形で MUTOS をビルドします．`ci/rust.sh` は，コードの書式，clippy（警告はすべてエラーとして扱います），ドキュメントを検査し，dev と release の両方のプロファイルでテストを実行します．`bash ci/targets.sh test` は，512 ビット幅のベクトルを使う x86-64-v4 向けにワークスペースをビルドし，プロセッサーが AVX-512 を備えていればテストも実行します．`bash ci/reuse.sh` は，固定したバージョンの REUSE ツールを専用の環境に入れて，すべてのファイルの著作権とライセンスの表記を検査します．

```bash
bash ci/fuzz.sh setup
```

```bash
bash ci/fuzz.sh 60 fuzz-run/corpora fuzz-run/crashes
```

`ci/fuzz.sh` は，x86-64 の Linux で，`fuzz/libfuzzer` の各ターゲットを，指定した秒数ずつ libFuzzer でファズし，増えたコーパスと失敗した入力を，指定したフォルダに残します．`setup` は，このスクリプトが固定している nightly の Rust と cargo-fuzz を，rustup を通して入れます．`bash ci/python.sh` は，mpmath で定数を導き，テストの参照を書く `scripts/` のスクリプトを，ruff で検査します．手動で起動するワークフロー `measure.yml` は，GitHub のランナーの x86-64 と AArch64 のプロセッサーの上で，`mutos-kernels` の共有の部品の時間を，命令セットのレベルごとに測ります（`ci/measure.sh`）．アセンブラーのループを渡すと，代わりにそれを x86-64 のプロセッサーの上で測ります．カーネルを書く前に，取りうる形を比べるために使います（`ci/loops.rs`）．

## 脆弱性の報告

悪用できるおそれのある不具合は，公開の Issue ではなく，[SECURITY.ja.md](SECURITY.ja.md) の方法で報告してください．

## ライセンス

MUTOS は，GNU Affero General Public License バージョン 3 またはそれ以降のバージョン（`LICENSES/AGPL-3.0-or-later.txt`）のもとで配布する自由ソフトウェアです．各ファイルは，[REUSE](https://reuse.software/) 仕様の形式で著作権者とライセンスを示しています．

VST は Steinberg Media Technologies GmbH の登録商標です．
