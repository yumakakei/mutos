<!--
SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
SPDX-License-Identifier: GPL-3.0-or-later

このファイルは docs/ALGORITHMS.md の日本語版で，MUTOS の一部です．SPDX の行は，著作権者とライセンス（GNU General Public License バージョン 3 またはそれ以降のバージョン，LICENSES/GPL-3.0-or-later.txt）を，REUSE 仕様に沿った機械可読な形式で示しています．
-->

# MUTOS の共通の計算部品

[English](ALGORITHMS.md) | 日本語

この文書は，複数のノードにまたがって使うアルゴリズム（変換，畳み込み，サンプルレートの変換，フィルター，最適化など）を設計し，その根拠となる文献を示す．[docs/NODES.ja.md](NODES.ja.md) の各ノードは，ここに定める部品の組み合わせとして実装する．

[docs/DESIGN.ja.md](DESIGN.ja.md) の原則，特に原則 5（定数値をハードコードしない），DESIGN §6 の精度と決定性，DESIGN §7 のアセンブリの規則を，すべて前提とする．

## 1. 方針

- **共通化：** 複数のノードで使うアルゴリズムは，一か所に実装して共有する．同じ処理を，別々のノードに重複して書かない．
- **プランと実行の分離：** FFT の長さ，フィルターの係数，畳み込みの分割の配置など，パラメーターから決まる準備の計算は，**プラン**として，オーディオスレッドの外で作る（NODES §1.1 の準備）．オーディオスレッドはプランを実行するだけで，メモリの確保も係数の計算もしない（DESIGN §5）．FFTW のプランと実行の分離に倣う．
  - 同じプラン（同じ長さの FFT など）を複数のノードが使う場合は，スケジュールのコンパイルの段階で，一つの読み取り専用のプランを共有させる．プランの解放は，オーディオスレッドの外で行う（DESIGN §5）．
  - **プランは決定的に作る．** プランは，パラメーターと命令セットのレベル（DESIGN §7.3）だけの関数とする．FFTW の measure 方式のように，実行時間を測ってアルゴリズムを選ぶことはしない．測ると負荷によって選ばれるプランが変わり，同じ機械でも出力の末尾のビットが変わって，DESIGN §6.2 の保証が崩れるためである．
  - 重いプラン（長い FIR の最適化による設計など）は，ワーカースレッドで作る．リアルタイムの再生では，新しいプランが公開されるまで，古いプランで鳴らす．書き出しとプリレンダーは，プランができるのを待ってから計算するので，結果はプランの作成にかかった時間によらない．
- **参照実装と最適化版：** 各部品は，まず portable な Rust の参照実装を持つ．アセンブリ版は，測定で速いと示されたときだけ加え，参照実装と突き合わせてテストする（DESIGN §7）．
- **決定性：** 同じプランと同じ入力からは，スレッドのタイミングによらず，同じ出力を出す（DESIGN §6.2）．並列化する場合も，和の順序を固定する．
- **振る舞いを変えるものは設定とし，実装の選択はプランが決める：**
  - **振る舞いを変えるもの**（窓関数，フィルターの長さと特性，遅延，位相の特性，畳み込みの分割による遅延など）は，利用者が設定できるパラメーターにする（DESIGN の原則 5）．
  - **理論上は結果を変えない実装の選択**（FFT の基数や分解の順序，SIMD の経路，ループの分割など）は，利用者の設定にはしない．丸めの末尾と速さが変わるだけで，音の意味は変わらないためである．プランが，パラメーターと命令セットのレベルから決定的に選ぶ．
  - ベンチマークと検証のために，実装の選択を上書きする開発者向けの手段（Keptone の `KEPTONE_ISA` に倣った環境変数など）は持つ．これはプロジェクトには保存しない．
- 精度：内部の計算は f64 で行う（DESIGN §3.1）．
- **精度の約束：** 各部品は，丸め誤差の解析から導いた誤差の上界を示す．テストは，参照との差がその上界に収まることを確かめる（DESIGN §6.1）．上界は，§2 の各部品の項に示す．
- **参照：** 合算，FFT，IIR フィルター，ハーフバンドの段の実行は，テストが同じ定義の計算を，正確に，または Dekker と Knuth の誤差のない変換による double-double の演算でやり直す．binary64 を測るのに十分な精度があり，データのファイルが要らず，どの長さの入力にも使える．超越関数を含む設計（Bessel と楕円のフィルターの極，Kaiser 窓の Bessel 関数 $`I_0`$，楕円のハーフバンドの係数など）は，mpmath が高い精度で計算した値と比べる．その値は，テストのデータとして置く．
- **状態：** 状態を持つ部品は，初期化でき，状態のスナップショットを取って復元できる（NODES §1.1）．出力は，入力をどうブロックに分けて与えるかによらない（DESIGN §6.2）．各サンプルの後で，引数で受け取った `engine.flush_below` と `engine.nonfinite_state` の規則を，再帰的な状態に適用する（NODES §1.4）．過去の入力を保持するだけの FIR のディレイラインには適用しない．
- **実行中は確保しない：** プランの実行はメモリを確保しない．テストは，実行するスレッドの確保の回数を数えて，これを確かめる．
- **ファズ：** すべての部品を，設定の空間全体と，任意の信号（NaN，無限大，非正規化数，巨大な値，長さ 0 と極端な長さを含む）でファズする（DESIGN §13）．パニックしないこと，確保の失敗がエラーになること，入力の分け方によらず同じ出力になることを確かめる．
- **NaN：** 演算が作る NaN の符号とペイロードを，Rust は定めていない（Rust の RFC 3514）．また，コンパイラーは加算の 2 つのオペランドをどちらの順序でも計算しうる．そのため，部品が同じビットを約束するところでも，NaN については NaN であることだけを約束する（DESIGN §6.2）．

## 2. 決まっている部品

### 2.1 2 のべき乗倍のリサンプリング：多段のハーフバンドフィルター

- 変換の比が 2 のべき乗のときは，**2 倍ずつの段を重ねる多段のハーフバンドフィルター**で行う．オーバーサンプリングの多くは，この場合に当たる．
- ハーフバンドの FIR（線形位相）と IIR（低遅延，軽量）は選べる（原則 5）．既定は，クリップの読み込みとデバイス出力では FIR とし，ノードの内部のオーバーサンプリングでは，用途ごとに測定して決める．

### 2.2 分割畳み込み

- 分割の配置（ブロックの長さの列）は設定できる（原則 5）．分割は遅延を決めるので，振る舞いを変えるもの（§1）に当たる．既定値は，遅延の要求と FIR の長さから，コストモデル（演算の回数の見積もり）による最適化で，決定的に求める．実行時間は測らない．

### 2.3 IIR フィルター

- 高次のフィルターは，常に **2 次セクションのカスケード**（奇数次なら 1 次の段を 1 つ加える）として表す．高次の直接形は，極が単位円に近い場合（低い遮断周波数，高い Q）に，係数の丸めで不安定になるので使わない．
- 係数と状態は f64 で持つ．
- ローパス，ハイパスなどの各種のフィルターは，**次数を指定できる**．
- **パラメーターを時間とともに変える場合は，状態変数フィルター（SVF）を既定にする．** 台形積分（TPT，ゼロ遅延フィードバック）による SVF は，パラメーターを速く動かしても安定で，オートメーションや変調に向く（Zavalishin，Simper）．
- **係数の補間は，SVF のパラメーター（$`g`$ と $`k`$）の空間で行う．** 直接形の係数（$`b`$ と $`a`$）を線形補間すると，途中の係数が不安定な極を持ちうる．SVF のパラメーターの補間には，この問題がない．
- **周波数応答の評価：** すべての線形時不変（LTI）のノードは，任意の周波数での複素の周波数応答を返す関数を持つ．2 次セクションなら，閉じた式で評価できる．

### 2.4 テーブルによる反微分アンチエイリアシング

- 反微分によるアンチエイリアシング（ADAA）は，非線形の関数を，離散時間の信号を連続時間に補間したものに適用し，その結果を連続時間で畳み込んでから，サンプリングし直すと考える．1 次の場合は，非線形の関数 $`f`$ の反微分 $`F`$ の，入力の隣り合う 2 サンプルの間の差を，入力の差で割ったものを出力にする（Parker ら 2016，Bilbao ら 2017）．

```math
y[n] = \frac{F(x[n]) - F(x[n-1])}{x[n] - x[n-1]}, \qquad F(x) = \int_{0}^{x} f(u) \, \mathrm{d}u
```

- MUTOS は，非線形の関数をテーブルとして持ち，その反微分をテーブルの数値積分で求める（ADAA-LUT，Gabrielli と Squartini 2025）．解析的な反微分が要らないので，**利用者が描いた任意の伝達関数**にも，そのまま ADAA をかけられる．原則 5 と相性がよい．計算時間も，解析的な ADAA より短い．

### 2.5 LTI の解析：サブグラフの周波数応答

- LTI のノードだけからなるサブグラフ（DESIGN §3.4）は，全体の周波数応答を，内部のノードの周波数応答（§2.3）から合成して求める．
  - 直列は積，並列（分岐して合流）は和である．
  - 合流の前に遅延補正（DESIGN §3.5）が挿入する遅延 $`D`$ も，$`\mathrm{e}^{-\mathrm{j} \omega D}`$ の因子として含める．含めないと，線形位相のフィルターと IIR を並列にした場合などで，表示する応答が実際と食い違う．
- 用途：
  - **サブグラフとして作った EQ の画面に，全体の周波数応答の曲線を描く**（NODES §2.4）．設定画面はノードの設定そのもの（DESIGN の原則 4）なので，EQ をサブグラフにしても，利用者は従来の EQ と同じ曲線を見られる．
  - 自動最適化の目的関数（NODES §3）の評価．
- 非線形や時変のノードを含むサブグラフには，この解析を適用せず，その旨を画面に示す．

### 2.6 スケジュールのコンパイルでの融合

- サブグラフを平らに展開する（DESIGN §3.4）と，たとえば 8 帯域の EQ は，8 つのフィルターのノードが一列に並んだものになる．そのまま実行すると，ノードごとにブロックの全体を読み書きするので，メモリの往復が 8 回になる．
- スケジュールのコンパイルの段階で，分岐のない直列の鎖のうち融合できるもの（2 次セクションのカスケード，ゲインなど）を，**1 回の読み書きで処理する一つのカーネルに融合する**．stable-diffusion.assembly の演算の融合（[`sources/fusion.cc`](https://github.com/yumakakei/stable-diffusion.assembly/blob/main/sources/fusion.cc)）と同じ考え方である．
- **融合の前後で，出力はビット単位で一致しなければならない．** 融合は計算の順序を変えずに，メモリの往復だけを省く．これにより，DESIGN §6.2 の決定性を保ち，融合した実装と融合しない実装を突き合わせてテストできる（DESIGN §13.4 の差分のテスト）．
- 融合は実装の選択（§1）なので，利用者の設定にはしない．調査のために融合を無効にする開発者向けの手段を持ち，これはプロジェクトには保存しない．

### 2.7 固定形の二分木による合算

- ミキサーは入力を要素ごとに合算する．入力を計算するスレッドが終わった順ではなく，入力の数だけで形が決まる二分木で足す（DESIGN §6.2）．$`n \ge 2`$ 個の入力の木は，入力の順序のまま，最初の $`\lceil n/2\rceil`$ 個を左の部分木で，残りを右の部分木で合算し，各部分木も同じ規則で形が決まる．各ノードは，左の部分木の和に右の部分木の和を加える．
- 各ノードは 1 回の加算なので，ノードをどうスケジュールしても，和は同じ数になる．エンジンは，各ノードを，2 つの子がそろった時点でどのスレッドでも計算できる 1 つの処理にする（`mutos_kernels::sum`）．
- 木の深さは $`d = \lceil \log_2\,n\rceil`$ なので，$`x_1, \ldots, x_n`$ の和の計算値 $`\hat{s}`$ と正確な和 $`s`$ の差は，次の上界に収まる．入力を 1 つずつ順に加えた場合の上界は，$`\gamma(n - 1)\sum_i \lvert x_i\rvert`$ になる（Higham 2002，§4.2）．

```math
\lvert \hat{s} - s\rvert \le \gamma(d) \sum_{i=1}^{n} \lvert x_i\rvert, \qquad \gamma(d) = \frac{du}{1 - du}, \qquad u = 2^{-53}
```

- 結果が非正規化数になる加算は正確なので，上界にアンダーフローの項は要らない．上界は，部分和がオーバーフローしない限り成り立つ．入力がないときの和は +0 で，1 つのときはその入力の複製である．
- テストは，和を，カーネルとは別に組んだ木と，特殊な数とランダムなバイト列で比べる（ファズのターゲットが確かめる性質）．また，Shewchuk の展開による正確な和と，あらゆる大きさの数，打ち消し合う対，50 000 個の入力で比べ，上界に収まることを確かめる．

### 2.8 離散フーリエ変換

- $`n`$ 個の複素数の順変換は $`X_k = \sum_{m=0}^{n-1} x_m\,\mathrm{e}^{-2\pi\mathrm{j}\,km/n}`$ で，逆変換は同じ式の $`+2\pi\mathrm{j}`$ のものである．FFTW と同じく，どちらも正規化しないので，順変換の逆変換は入力の $`n`$ 倍になる．$`n`$ 個の実数の変換は 0 から $`\lfloor n/2\rfloor`$ までのビンを出し，その逆変換は，ビン 0 とビン $`n/2`$ については実部だけを使う（`mutos_kernels::fft`）．
- **プランの選択**は，長さだけの関数である（§1）．長さは決まった順で基数に分ける．割り切れるだけの 4，残れば 1 つの 2，3 と 5，そのほかの素因数を小さい順に，である．各段は Stockham の自己整列の形で動き，バッファを順に読み書きするので，ビット反転の並べ替えは要らない．基数 2，3，4，5 のバタフライは個別に書き，それより大きい素数は素朴な和で計算する．
- **Bluestein のアルゴリズム**は，5 より大きい素因数を持つ長さで，決まった演算の回数の見積もりがそのほうが軽いとするときに使う（Rabiner，Schafer，Rader 1969）．chirp $`w_m = \mathrm{e}^{-\pi\mathrm{j}\,m^2/n}`$ によって変換は畳み込みになり，それを，素因数が 2，3，5 だけの $`2n - 1`$ 以上で最小の長さ $`L`$ の変換で巡回的に計算する．各 $`w_m`$ の位相は，整数 $`m^2 \bmod 2n`$ から正確に取る．
- **実数の変換**は，偶数の長さ $`n = 2h`$ では，長さ $`h`$ の $`z_m = x_{2m} + \mathrm{j}\,x_{2m+1}`$ の複素変換と，それを偶数の部分と奇数の部分に分ける 1 回の処理で計算する．奇数の長さでは，同じ長さの複素変換で計算する．
- **回転因子**は，プランを作るときに double-double で計算する．1 回転の $`k/n`$ の角度を整数の演算だけで 8 分の 1 の円に還元し，その範囲の始めか終わりからの $`\pi/4`$ 以下の角度について，余弦と正弦をテイラー級数で求める．$`n`$ 個のテーブルは，約 $`2\sqrt{n}`$ 個のその値と，それらの積から作る．各回転因子は 1 回だけ丸め，真の値が中点から自身の $`2^{-100}`$ 以内にある場合を除いて，真の値に最も近い binary64 になる．誤差は自身の $`\mu = u\,(1 + 2^{-40})`$ 以下である（$`u = 2^{-53}`$）．libm を使わないので，プランはどのシステムでも同じビットになる．
- **上界：** 各プランは自身の誤差の上界を持つ．オーバーフローしない限り，$`x`$ の変換の計算値 $`\hat{y}`$ は，正確な変換 $`y`$ から 2 ノルムで $`s\,\lVert x\rVert_2 + f`$ 以内にある．$`f`$ は，正規化数より小さいところでの丸めが加えるものの上界である．基数 $`R`$ の段の誤差は，その出力のノルムの $`\eta`$ 以下である．内訳は，回転因子の積（それぞれ $`2u`$ 以内，Jeannerod ら 2017）と，バタフライ（$`c(R)\,u`$ 以内）である．各段は $`\sqrt{R}`$ 倍のユニタリな写像なので，段の誤差は，変換のノルム $`\sqrt{n}\,\lVert x\rVert_2`$ の $`\varepsilon`$ に重なる（Higham 2002，§24.1）．

```math
\eta = 2u + \mu\,(1 + 2u) + c(R)\,u\,(1 + 2u + \mu\,(1 + 2u)), \qquad \varepsilon = \prod_i (1 + \eta_i) - 1, \qquad s = \varepsilon\,\sqrt{n}
```

- $`c(R)`$ は，基数 2，3，4，5 について 1，4.163332，2.121321，5.774946 で，`scripts/fft_constants.py` が各バタフライの演算から導く．丸めが丸める値の行列を $`W`$，その誤差が出力に届く道筋の行列を $`G`$ として，$`c(R) = \lVert G\rVert_2\,\lVert W\rVert_2/\sqrt{R}`$ である．素数 $`p`$ の素朴な和については，Parseval の等式から $`c(p) = 2\sqrt{(p - 1)(3p - 1)}`$ になる．2 次の項のために，$`\eta`$ を自身の $`2^{-30}`$ だけ上げる．
- **Bluestein の上界**は，chirp の積と，長さ $`L`$ の変換の誤差を，畳み込みを通して加える．$`x_m w_m`$ の変換を $`\lVert x\rVert_1 \le \sqrt{n}\,\lVert x\rVert_2`$ で抑えるので，どの入力にも成り立つ代わりに，変換に対して $`\sqrt{n}`$ に比例して大きくなる．**実数の変換の上界**は，複素変換の上界に，偶数と奇数の部分に分ける処理の誤差を加える．
- $`s/(\sqrt{n}\,u)`$ の例：$`n = 1024`$ で 25.6，65536 で 41.0，1000 で 35.4，素数 19 で 66.5．Bluestein のアルゴリズムでは，1009 で 2491，65537 で 27288．
- プランの実行はメモリを確保しない．呼び出し側が作業用のバッファを渡すので，1 つの読み取り専用のプランを複数のノードで共有できる．
- テストは，回転因子を 300 ビットの mpmath の値と比べ（`scripts/twiddle_references.py`），変換を double-double の参照と比べる．参照自体も素朴な和と突き合わせてある．300 までのすべての長さと，それより長い長さ（Bluestein のアルゴリズムを使う素数を含む）で，あらゆる大きさの数と非正規化数について，上界に収まることを確かめる．

## 3. 文献

プランと実行：

- M. Frigo, S. G. Johnson, "The Design and Implementation of FFTW3," *Proceedings of the IEEE*, 93(2), 2005. https://math.mit.edu/~stevenj/papers/FrigoJo05.pdf

多段のハーフバンドフィルター：

- R. E. Crochiere, L. R. Rabiner, "Further Considerations in the Design of Decimators and Interpolators," *IEEE Transactions on Acoustics, Speech, and Signal Processing*, ASSP-24(4), 296–311, 1976. https://web.ece.ucsb.edu/Faculty/Rabiner/ece259/Reprints/105_further%20considerations.pdf
- "Optimizing the Half-band Filters in Multistage Decimation and Interpolation," DSPRelated. https://www.dsprelated.com/showarticle/903/optimizing-the-half-band-filters-in-multistage-decimation-and-interpolation.php
- L. de Soras, HIIR（ポリフェーズのオールパスによるハーフバンドの IIR）． http://ldesoras.free.fr/prod.html#src_hiir

分割畳み込み：

- W. G. Gardner, "Efficient Convolution without Input-Output Delay," AES, 1995. https://aes2.org/publications/elibrary-page/?id=7957
- G. Garcia, "Optimal Filter Partition for Efficient Convolution with Short Input/Output Delay," AES 113th Convention, Paper 5660, 2002. https://aes2.org/publications/elibrary-page/?id=11275
- F. Wefers, M. Vorländer, "Optimal Filter Partitions for Real-Time FIR Filtering using Uniformly-Partitioned FFT-based Convolution in the Frequency-Domain," DAFx-2011. https://dafx.de/paper-archive/details/fWi-8K36aSnULRLT-W7z2A
- F. Wefers, *Partitioned convolution algorithms for real-time auralization*, doctoral thesis, RWTH Aachen, 2015. https://doi.org/10.18154/RWTH-2015-02185

状態変数フィルター：

- V. Zavalishin, *The Art of VA Filter Design*, rev. 2.1.2, Native Instruments, 2020. https://web.archive.org/web/20260201221722/https://www.native-instruments.com/fileadmin/ni_media/downloads/pdf/VAFilterDesign_2.1.2.pdf
- A. Simper, 線形の台形積分による SVF（Cytomic の技術資料）．chowdsp_utils の実装の解説． https://ccrma.stanford.edu/~jatin/chowdsp/chowdsp_utils/classchowdsp_1_1StateVariableFilter.html

反微分によるアンチエイリアシング：

- J. D. Parker, V. Zavalishin, E. Le Bivic, "Reducing the Aliasing of Nonlinear Waveshaping Using Continuous-Time Convolution," DAFx-2016. https://dafx.de/paper-archive/details/vem_XXF5qBbfiWOH2RVVAA
- S. Bilbao, F. Esqueda, J. D. Parker, V. Välimäki, "Antiderivative Antialiasing for Memoryless Nonlinearities," *IEEE Signal Processing Letters*, 24(7), 2017. https://aaltodoc.aalto.fi/items/470aab15-1702-4ccf-a148-24e6173079fb
- L. Gabrielli, S. Squartini, "Simplifying Antiderivative Antialiasing with Lookup Table Integration," DAFx-2025. https://dafx25.dii.univpm.it/wp-content/uploads/2025/08/DAFx25_paper_30.pdf

合算と誤差のない変換：

- N. J. Higham, *Accuracy and Stability of Numerical Algorithms*, 2nd ed., SIAM, 2002. https://doi.org/10.1137/1.9780898718027
- T. J. Dekker, "A Floating-Point Technique for Extending the Available Precision," *Numerische Mathematik*, 18, 224–242, 1971. https://doi.org/10.1007/BF01397083
- J. R. Shewchuk, "Adaptive Precision Floating-Point Arithmetic and Fast Robust Geometric Predicates," *Discrete & Computational Geometry*, 18(3), 305–363, 1997. https://people.eecs.berkeley.edu/~jrs/papers/robustr.pdf
- Rust RFC 3514, "Float semantics." https://rust-lang.github.io/rfcs/3514-float-semantics.html

離散フーリエ変換：

- M. Reinecke, pocketfft（NumPy と SciPy が使う，混合基数の FFT，実数の FFT，Bluestein のアルゴリズム）． https://gitlab.mpcdf.mpg.de/mtr/pypocketfft
- C. Van Loan, *Computational Frameworks for the Fast Fourier Transform*, SIAM, 1992（§1.7，Stockham の自己整列の形）． https://doi.org/10.1137/1.9781611970999
- L. R. Rabiner, R. W. Schafer, C. M. Rader, "The Chirp z-Transform Algorithm and Its Application," *Bell System Technical Journal*, 48(5), 1249–1292, 1969. https://doi.org/10.1002/j.1538-7305.1969.tb04268.x
- C.-P. Jeannerod, P. Kornerup, N. Louvet, J.-M. Muller, "Error Bounds on Complex Floating-Point Multiplication with an FMA," *Mathematics of Computation*, 86(304), 881–898, 2017. https://doi.org/10.1090/mcom/3123
- M. Joldes, J.-M. Muller, V. Popescu, "Tight and Rigorous Error Bounds for Basic Building Blocks of Double-Word Arithmetic," *ACM Transactions on Mathematical Software*, 44(2), 2017. https://doi.org/10.1145/3121432
