<!--
SPDX-FileCopyrightText: 2026 Yuma Kakei <yumasansansan@gmail.com>
SPDX-License-Identifier: AGPL-3.0-or-later

このファイルは docs/ALGORITHMS.md の日本語版で，MUTOS の一部です．SPDX の行は，著作権者とライセンス（GNU Affero General Public License バージョン 3 またはそれ以降のバージョン，LICENSES/AGPL-3.0-or-later.txt）を，REUSE 仕様に沿った機械可読な形式で示しています．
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
- **段**（`mutos_kernels::halfband`）．$`m`$ 段のプランは $`2^m`$ 倍のリサンプリングを行う．段 $`\ell`$ は，基本のレート $`f_{\mathrm{s}}`$ の側の 1 から最も高いレートの側の $`m`$ まであり，$`2^{\ell-1}f_{\mathrm{s}}`$ と $`2^{\ell}f_{\mathrm{s}}`$ の間で動く．通過域 $`p`$ は，高い方のレートの 1 サンプルあたりの周期数で表す．間引きの段は，1 サンプルおきに残すときに帯域 $`[1/2 - p, 1/2]`$ を通過域 $`[0, p]`$ に折り返し，補間の段は，各サンプルの後に 0 を挿入するときに通過域の像をそこに置くので，各段はその帯域を阻止する．基本のレートの 1 サンプルあたり $`p_0`$ の通過域に対して，段 $`\ell`$ は $`p_0/2^{\ell}`$ を通し，遷移帯域 $`1/2 - p_0/2^{\ell-1}`$ は段 1 で最も狭い．間引きでは最後の段が，補間では最初の段が最も急峻で，ほかの段は係数が少なくて済む（Crochiere と Rabiner 1976）．各段は自分の種類，通過域，減衰を持ち，プランはそれらをそのまま，あるいは段ごとに変えて受け取る．
- **Kaiser 窓の段**（線形位相）は，$`d`$ を奇数として $`2d + 1`$ 個のタップを持ち，理想のハーフバンドのタップに Kaiser 窓を掛けたものである（Kaiser 1974）．$`h_0 = 1/2`$，ほかの偶数の $`n`$ では $`h_n = 0`$，$`h_{-n} = h_n`$ で，奇数の $`n`$ では次のとおりである．

```math
h_n = \frac{\sin(\pi n/2)}{\pi n}\,\frac{I_0\left(\beta\sqrt{1 - (n/d)^2}\right)}{I_0(\beta)}
```

- $`I_0`$ は，そのべき級数 $`\sum_j q^j/(j!)^2`$，$`q = x^2/4`$（DLMF 10.25.2）を double-double で足して求める．各タップの $`q`$ は $`(\beta/(2d))^2(d - n)(d + n)`$ とし，$`1 - (n/d)^2`$ を作らない．項の添字の平均は $`x/2`$ 未満なので（DLMF 10.37），1 回だけ丸めた各タップは，binary64 が $`I_0(\beta)`$ を表せる約 713.99 までのすべての $`\beta`$ で，自身の $`u\,(1 + 2^{-38})`$ 以内にある（$`u = 2^{-53}`$）．
- $`\beta`$ と $`d`$ は，設計の減衰に対する Kaiser の推定から決める．設計の減衰は，求める減衰 $`A`$ から始め，次の阻止域の上界が $`10^{-A/20}`$ 以下になるまで 1 dB ずつ上げる．ただし，上界の床がそれより大きければ床までとする．床は，上界自身の丸めと，タップの丸めが応答を変えうる量の和の 4 倍を，上界の除数で割ったもので，上界が実際のタップについて保証できる最小の値である．設計の減衰を上げると長さとともに $`\beta`$ も上がり，$`A`$ の $`\beta`$ のまま長くするより少ないタップで $`A`$ を満たす．
- **阻止域の上界**（Szegő の不等式，Totik 2012 の述べる形）．$`\theta = \pi - \omega`$ とすると阻止域は $`\theta \in [0, 2\pi p]`$ で，そこで応答は $`\sum_k c_k\cos\,k\theta`$（$`c_0 = h_0`$，$`c_k = 2(-1)^k h_k`$）である．$`\sin(\theta/2) = \sin(\psi/2)\,\sin\,\pi p`$ とおくと，これは $`[0, \pi]`$ の上の $`d`$ 次の余弦多項式 $`\tilde{H}(\psi)`$ になり，その最大の絶対値 $`\delta`$ が阻止域のものである．Szegő の不等式から $`\tilde{H}'^2 + d^2\tilde{H}^2 \le d^2\delta^2`$ なので，$`\lvert\tilde{H}\rvert`$ が $`\delta`$ に達する点から $`\rho \lt \pi/(2d)`$ 以内では，その値は $`\delta\cos\,d\rho`$ 以上である．点 $`\psi_i = i\pi/J`$（$`i = 0, \ldots, J = 8d`$）を double-double でそれぞれ $`1.001u`$ 以内に置き，Clenshaw の漸化式を Reinsch が変形したもので binary64 の和を自身の $`E`$ 以内に求めると，その最大の絶対値 $`M`$ から次の上界が得られる．$`S_1 = \sum_k k\lvert c_k\rvert`$，$`S_0 = \sum_k\lvert c_k\rvert`$，$`w = (6d + 8)u \le 1/2`$ である．上界は実際のタップについて $`\delta`$ 以上で，$`E`$ を除けば $`\delta`$ の 2 % 以内にあり，計算には $`8d^2`$ ステップかかる．

```math
\delta \le \frac{M + E}{\cos(\pi/16 + 1.01ud)}, \qquad E = (u\,(4.9S_1 + 4.5S_0) + (d + 1)\,2^{-1073})(1 + 2w)
```

- **楕円の段**（2 本のオールパスの経路，Valenzuela と Constantinides 1983）は，de Soras の HIIR の式で，ノームを正確に求めて，double-double で設計する．係数は経路に交互に属し，奇数番目が $`A_0`$ に，偶数番目が $`A_1`$ に入る．各 $`a_c`$ は $`(0, 1)`$ にある．

```math
H(z) = \frac{A_0(z^2) + z^{-1}A_1(z^2)}{2}, \qquad A_i(z) = \prod_c \frac{a_c + z^{-1}}{1 + a_c z^{-1}}
```

- 選択度は $`k = \tan^2\,\pi p`$ で，$`k' = \sqrt{\sin\,\pi\Delta}/\cos^2\,\pi p`$（$`\Delta = 1/2 - 2p`$）は，$`\Delta`$ が小さくなるときの打ち消しなしに $`\sqrt{1 - k^2}`$ に等しい．ノーム $`q = \mathrm{e}^{-\pi K(k')/K(k)}`$（DLMF 22.2.1）と補母数のノーム $`q'`$ は $`\ln\,q\,\ln\,q' = \pi^2`$ を満たすので，小さい方は $`\mathrm{e}^{-\pi}`$ 以下である．それを，Jacobi の $`\lambda = (1 - \sqrt{k'})/(2(1 + \sqrt{k'}))`$ あるいは補母数の $`\lambda`$ から，次の式を 7 回反復して求める（DLMF 20.2，22.2.2）．各反復は誤差を $`8q^4 \le 2^{-15}`$ 倍以下に縮め，7 回で $`q`$ の $`2^{-123}`$ が残る．$`p = 2^{-100}`$ 未満では，ノームは $`(\pi p)^4/16`$ である．

```math
q \leftarrow \lambda\,\frac{1 + 2q^4 + 2q^{16}}{1 + q^8 + q^{24}}
```

- 次数 $`N`$ は，阻止域の電力のピークの上界 $`4q^{N/2}/(1 + 4q^{N/2})`$ が $`10^{-A/10}`$ 以下になる最小の奇数である（DLMF 20.2，22.2.2）．すなわち，$`\varepsilon = 10^{-A/10}`$ として，$`2(\log_2\,\varepsilon - 2 - \log_2(1 - \varepsilon))/\log_2\,q`$ 以上の最小の奇数である．
- 係数は $`a_c = (1 - x_c)/(1 + x_c)`$（$`c = 1, \ldots, (N - 1)/2`$）で，$`w_c = \sqrt{k}\,\mathrm{sn}(2cK/N, k)`$ の $`x_c = \mathrm{dn}\,\mathrm{cn}/(1 + w_c^2)`$ を，小さい方のノームのテータ関数で求める（DLMF 20.2，22.2）．それが $`q'`$ のときは Jacobi の虚変換を通す（DLMF 20.7）．こうして，sn が 1 に近づくときに打ち消し合う $`1 - kw^2`$ と $`1 - w^2/k`$ を作らない．角度はすべて 1 回転の $`4N`$ 分の整数で，正確に還元する．符号の混じる和は，最初の項から 2 番目の項へ $`3\mathrm{e}^{-\pi} \lt 0.13`$ 倍以下に小さくなるので，どれも打ち消し合わない．各係数は真の値から $`u\lvert a\rvert + 2^{-90}`$ 以内にあり，$`[0, 1 - u]`$ に収めるので，どのセクションの極も単位円に届かない．
- 段の 0 Hz での群遅延は，高い方のレートのサンプル数で，各セクションの $`2(1 - a_c)/(1 + a_c)`$ と 1 の和の半分である．Kaiser 窓の段は，どの周波数でも $`d`$ だけ遅れる．プランの遅延は，基本のレートのサンプル数で，各段の遅延を $`2^{\ell}`$ で割った和である．
- **減衰が** $`20\,\log_{10}\,2^{53} \approx 319.09`$ dB（$`u`$ の減衰）**を超えるときは**，binary64 ではどの阻止域についても保証できないので，どちらの種類の段もその値として扱う．
- **実行．** 間引きと補間は 1 チャンネルの状態を持ち，読み取り専用のプランとともに動く．プランは，それを使うすべてのチャンネルとノードで共有する．各段は，サンプルを順に，どれも同じ演算に通すので，出力は入力の分け方によらない．状態は，メモリを確保せずに，初期化し，スナップショットを取り，復元できる．
  - 間引きの段は，偶数の入力 $`n = 2k`$ ごとに出力を出す．Kaiser 窓の段は $`\sum_j h_j(x_{2k-d+j} + x_{2k-d-j})`$ を奇数の $`j`$ について $`d`$ から 1 まで計算し，最後に $`h_0 x_{2k-d}`$ を加える．楕円の段は，偶数の入力 $`e_k = x_{2k}`$ と奇数の入力 $`o_k = x_{2k-1}`$ から $`((A_0e)_k + (A_1o)_k)/2`$ を出し，2 つ目の半分を 1 つ目の半分に 1 回の融合積和で加える．各経路は入力の半分のレートで動く．
  - 補間の段は，入力 1 つにつき 2 つの出力を出す．出力は，0 を挿入した入力に対するフィルターの応答の 2 倍で，通過域の利得を 1 にする．Kaiser 窓の段は $`y_{2k} = \sum_j 2h_j(x_{k-(d-j)/2} + x_{k-(d+j)/2})`$ と $`y_{2k+1} = x_{k-(d-1)/2}`$ を，楕円の段は $`y_{2k} = (A_0x)_k`$ と $`y_{2k+1} = (A_1x)_k`$ を出す．
  - **Kaiser 窓の段の和の順序**は，命令セットのレベルによって違う（DESIGN §6.1）．portable 版は，入力の各対の和を丸めて 1 回の融合積和で加え，外側の対から内側の対へ進む．アセンブリのカーネルは，各入力を 1 回ずつの融合積和で，最も古いものから新しいものへ加え，補間の段では最後に和を 2 倍する．1 つの入力をベクトルの全レーンに配り，各レーンが自分の出力のタップを掛けるので，ベクトルとして読むのは，キャッシュラインに収まるように並べたタップだけになる．対の和では，入力のベクトルをあらゆる位置から読むので，512 ビットではその大半が 2 本のラインにまたがる．
  - セクションは $`y = (x_1 + ax) - ay_1`$ を計算し，各積を融合積和で加える．自身の直前の出力との積は最後に加える．セクションの次の計算が待つのは，それだけだからである．`engine.flush_below` と `engine.nonfinite_state` の規則は，各セクションの直前の出力に，そのサンプルごとに適用する（NODES §1.4）．直前の入力と，Kaiser 窓の段のディレイラインは，過去の入力を保つだけなので，そのままにする．1 つの経路のセクションは，IIR フィルターのセクションと同じように並べて動かす（§2.3）．アセンブリのカーネルは，同じ演算を，2 つの経路を並べて行う．各経路のセクションを 1 つずつ，ベクトルの 2 つのレーンに載せる．プロセッサーは，前のサンプルがセクションを通り終える前に次のサンプルを始めるので，1 つのセクションの再帰が次の計算を待たせる時間を，全セクションで使える．間引きの段の奇数の入力は，次の偶数の入力を待つ．
- **実行の上界．** Kaiser 窓の段の出力は，同じ入力に対する真の値から $`\gamma(K)\sum_m\lvert h_m\rvert\lvert x_m\rvert`$ 以内にある．$`K`$ は各項が経る丸めの回数で，portable 版では $`(d + 1)/2 + 2`$，カーネルでは $`d + 2`$ である．楕円のセクションは $`x_1 + ax`$ と $`y`$ をそれぞれ $`u`$ 以内に丸め，その誤差は $`G_s(z) = (1 + a_s z^{-1})^{-1}`$ と，経路の後のセクションを通って経路の出力に届く．出力は真の値から $`\sum_s\lVert G_s\rVert_1\,u\,(T_s + Y_s)`$ 以内にある．$`T_s`$ と $`Y_s`$ は，セクション $`s`$ の $`\lvert x_1 + a_sx\rvert`$ と $`\lvert y\rvert`$ の最大値である．間引きでは，経路の平均でもう 1 回丸める．テストが計算する事後の上界である．
- **応答．** 各段の応答と，その積であるプランの応答を，double-double で計算して 1 回だけ丸める．最も高いレートの 1 サンプルあたり $`t`$ の周波数で，段 $`\ell`$ はその高い方のレートの 1 サンプルあたり $`t\,2^{m-\ell}`$ の周波数を受け取る．各部分は，自身の $`u`$ と，double-double の誤差の上界の和の以内にある．
- テストは，mpmath（`scripts/halfband_references.py`）と比べて，楕円の段のノーム（どれも真の値に最も近い binary64），次数，係数，遅延，応答と，Kaiser 窓の段のタップ，阻止域のピーク（上界はそれを 3 % 以内で抑える），応答，上界の点を確かめる．また，どの設計も条件を満たすこと，そして実行する段が，プロセッサーの持つ命令セットのすべてのレベルで，系列全体で計算する素朴な実装とビット単位で一致して上の演算を行うこと，double-double で計算する同じ段から上界以内にあること，入力の分け方とスナップショットによらないこと，規則どおりに状態を 0 にすること，メモリを確保しないことを確かめる．ファズのターゲットは，任意のパラメーターの 3 段までのプランと任意の信号で，同じことを確かめる．

### 2.2 分割畳み込み

- 分割の配置（ブロックの長さの列）は設定できる（原則 5）．分割は遅延を決めるので，振る舞いを変えるもの（§1）に当たる．既定値は，遅延の要求と FIR の長さから，コストモデル（演算の回数の見積もり）による最適化で，決定的に求める．実行時間は測らない．

### 2.3 IIR フィルター

- 高次のフィルターは，常に **2 次セクションのカスケード**（奇数次なら 1 次の段を 1 つ加える）として表す．高次の直接形は，極が単位円に近い場合（低い遮断周波数，高い Q）に，係数の丸めで不安定になるので使わない．
- 係数と状態は f64 で持つ．
- ローパス，ハイパスなどの各種のフィルターは，**次数を指定できる**．
- **パラメーターを時間とともに変える場合は，状態変数フィルター（SVF）を既定にする．** 台形積分（TPT，ゼロ遅延フィードバック）による SVF は，パラメーターを速く動かしても安定で，オートメーションや変調に向く（Zavalishin，Simper）．
- **係数の補間は，SVF のパラメーター（$`g`$ と $`k`$）の空間で行う．** 直接形の係数（$`b`$ と $`a`$）を線形補間すると，途中の係数が不安定な極を持ちうる．SVF のパラメーターの補間には，この問題がない．
- **周波数応答の評価：** すべての線形時不変（LTI）のノードは，任意の周波数での複素の周波数応答を返す関数を持つ．2 次セクションなら，閉じた式で評価できる．
- **セクション**（`mutos_kernels::iir`）．セクションは次の伝達関数で，1 次のものは $`b_2 = a_2 = 0`$ である．プランは，カスケードのセクションをその順に，それを実行する構造とともに持つ．プランは有限の係数だけを受け付け，SVF は極が単位円の内側にあるセクションだけを受け付ける．すなわち $`\lvert a_2\rvert \lt 1`$ かつ $`\lvert a_1\rvert \lt 1 + a_2`$，1 次では $`\lvert a_1\rvert \lt 1`$ で，どの比較も正確に行う．

```math
H(z) = \frac{b_0 + b_1 z^{-1} + b_2 z^{-2}}{1 + a_1 z^{-1} + a_2 z^{-2}}
```

- **構造．** どの構造も，自分の係数をセクションの係数から double-double で求め，1 回だけ丸める．直接形 I は $`y = b_2x_2 + b_1x_1 + b_0x - a_2y_2 - a_1y_1`$ を計算する．転置直接形 II の状態は，過去のサンプルが次の出力とその次の出力に与える分である．すなわち $`y = s_1 + b_0x`$，$`s_1 \leftarrow s_2 + b_1x - a_1y`$，$`s_2 \leftarrow b_2x - a_2y`$ である．MUTOS は，状態の和の中の出力を $`s_1 + b_0x`$ に置き換え，出力の丸めが再帰に入らないようにする．$`e_1 = b_1 - a_1b_0`$，$`e_2 = b_2 - a_2b_0`$ として，次の形になる．

```math
y = s_1 + b_0x, \qquad s_1 \leftarrow s_2 + e_1x - a_1s_1, \qquad s_2 \leftarrow e_2x - a_2s_1
```

- SVF は台形積分による Simper の形で，$`c_1 = (1 - a_1 + a_2)/4`$，$`c_3 = (1 + a_1 + a_2)/4`$，$`c_2 = \sqrt{c_1c_3}`$ によってセクションの伝達関数を実現する．これらは，Simper の $`1/(1 + g(g + k))`$ と，その $`g^2`$ 倍と $`g`$ 倍である．Simper の $`v = x - s_2`$，$`v_1 = c_1s_1 + c_2v`$，$`v_2 = s_2 + c_2s_1 + c_3v`$，$`s_1 \leftarrow 2v_1 - s_1`$，$`s_2 \leftarrow 2v_2 - s_2`$ を，1 サンプルが各積分器の状態に加える分として書く．$`h = 2c_2`$，$`p = 2c_3`$，$`d = 2(1 - c_1) = (3 + a_1 - a_2)/2`$ は，遮断周波数とともに小さくなっても，すべての桁を保つ．

```math
v = x - s_2, \qquad s_1 \leftarrow s_1 - ds_1 + hv, \qquad s_2 \leftarrow s_2 + hs_1 + pv, \qquad y = n_2s_2 + n_1s_1 + b_0x
```

- 出力の係数は $`n_1 = (e_1 - e_2)/(2h)`$ と $`n_2 = (e_1 + e_2)/(2p)`$ で，後者は 0 Hz での応答から $`b_0`$ を引いたものである．1 次のセクションの状態は 1 つで，$`d = h = 1 + a_1`$ として $`s_1 \leftarrow s_1 - ds_1 + hx`$，$`n_1 = e_1/(1 + a_1)`$ として $`y = n_1s_1 + b_0x`$ とする．
- **演算の順序．** 右辺の状態は，どれも更新する前の値である．どの和も左から計算し，最初の項より後の積は融合積和で加える．こうすると，セクションの次の計算が待つ演算は，直接形 I では 1 回，転置直接形 II では 2 サンプルごとに 3 回，SVF では 2 回になる．出力を戻す形と，$`v_1`$ と $`v_2`$ を使う形では，それぞれ 2 回と 3 回である．この待ち時間は，ベクトルの長さによらず，1 つのセクションの速さの上限を決める．状態を丸める回数も減るので，実行の誤差も小さくなる．
- **実行．** フィルターは 1 チャンネルの状態を持ち，読み取り専用のプランとともに動く．プランは，それを使うすべてのチャンネルとノードで共有する．各セクションは，サンプルを順に，どれも同じ演算に通すので，出力は，入力の分け方にも，どのセクションを一緒に動かすかにもよらない．状態は，メモリを確保せずに，初期化し，スナップショットを取り，復元できる．`engine.flush_below` と `engine.nonfinite_state` の規則は，各セクションの再帰的な状態に，そのサンプルごとに適用する（NODES §1.4）．対象は，直接形 I の直前の出力（その前の出力は，直前の出力だったときに適用済みである），転置直接形 II の 2 つの状態，SVF の 2 つ（1 次なら 1 つ）の状態である．
- **セクションを並べて動かす．** 1 つのセクションの中では，各サンプルの計算が直前のサンプルの計算を待つので，それだけではベクトルを生かせない．そこで，カスケードの 8 つまでのセクションを，それぞれ前のセクションより数サンプル遅らせて同時に動かし，1 本のベクトルにいくつかのセクションの同じ演算を載せる．1 つのセクションの再帰が次の計算を待たせる時間を，全セクションで使える．2 本以上のベクトルを使うときは，セクションを順にベクトルへ配る．最後のベクトル以外は，シャッフルなしで出力を次のベクトルに渡せる．直接形 I または SVF のセクションが 1 つだけのときは，待つのが自分の再帰だけで，x86-64 のカーネルを使っても短くならないので，portable 版で動かす．並べて動かす間は規則を適用せず，規則の対象になる状態が閾値を下回ったかどうかを記録する．下回ったか，有限でない状態があったときは，そのサンプルを，1 つずつのセクションで，規則を適用しながら計算し直す．0 の状態に規則は要らないので，無音と，1 次のセクションの 0 のままの第 2 の状態は，計算し直さずに済む．アセンブリのカーネルは，portable 版の演算を同じ順序で行うので，命令セットのどのレベルでも同じビットになる．
- **実行の上界．** 各演算は結果を $`u`$ 以内に丸め（$`u = 2^{-53}`$），その誤差は，結果が入る点からカスケードに入り，その点から先の応答を通って出力に届く．したがって出力は，同じ入力に対する正確な漸化式の出力から $`\sum_p\lVert h_p\rVert_1\,u\,V_p`$ 以内にある．$`h_p`$ は丸めの点 $`p`$ から出力までのインパルス応答，$`V_p`$ はそこで丸める値の最大の大きさである．これは事後の上界で，テストが double-double で計算する．
- **応答．** セクションの応答は，1 サンプルあたり $`t`$ の周波数で，正確な引数 $`t`$ と $`2t`$ の余弦と正弦から double-double で計算し，その誤差の上界も求める．1 回だけ丸めた各部分は，自身の $`u`$ とその上界の和の以内にある．プランの応答は，セクションの応答の積である．
- **RBJ の Cookbook の 2 次の設計**（`mutos_kernels::iir::design::cookbook`）．ローパス，ハイパス，ピークで 0 dB のバンドパス，ノッチ，オールパス，ピーキング，2 種類のシェルフを，$`\omega_0 = 2\pi f_0`$，$`\alpha = \sin\,\omega_0/(2Q)`$，ゲイン $`G`$ dB に対する $`A = 10^{G/40}`$ で求める．double-double で計算し，$`1 - \cos\,\omega_0`$ を $`2\,\sin^2(\omega_0/2)`$，$`1 + \cos\,\omega_0`$ を $`2\,\cos^2(\omega_0/2)`$ として，帯域の端で打ち消しが起きないようにする．$`a_0`$ で割って 1 回だけ丸めた各係数は，真の値から $`u\lvert c\rvert + 2^{-90}s`$ 以内にある．$`s`$ は，その係数を作る項を $`a_0`$ で割ったものの最大の大きさで，$`8\,\mathrm{max}(1, A)^2`$ 以下である．
- **整合（matched）の設計**（`design::matched`，Vicanek 2016）．2 次のローパス，ハイパス，バンドパス，ピーキングで，極はアナログのフィルターの極をインパルス不変法で写したもの，$`a_2 = \mathrm{e}^{-2q\omega_0}`$，$`a_1 = -2\mathrm{e}^{-q\omega_0}\,\cos(\sqrt{1 - q^2}\,\omega_0)`$ である（$`q \gt 1`$ では余弦は双曲線余弦になる）．$`q = 1/(2Q)`$ で，ゲイン $`G`$ のピーキングでは $`1/(2Q\sqrt{G})`$ である．分子は，選んだ周波数でアナログのフィルターの振幅に合わせる Vicanek の閉じた式から求めるので，ナイキスト周波数の近くで応答が縮まない．$`(1 - q^2)\,\omega_0^2`$ が 4 以内のときは，余弦をその級数で求めるので，$`q = 1`$ での平方根の傾きが上界に届かない．各値は double-double で計算し，その誤差の上界を計算とともに求め（running error analysis，Higham 2002，§3.3），設計はセクションとともに各係数の上界を返す．
- **アナログの原型**（`mutos_kernels::iir::prototype`）．$`2^{20}`$ までの任意の次数で，零点，極，ゲインを double-double で求める．$`H(s) = k\prod_i(s - z_i)/\prod_i(s - p_i)`$ で，遮断周波数はどれも 1 rad/s である．複素の根は，その共役（正確な鏡像）とともに持つ．$`\theta_k = \pi(2k - 1)/(2N)`$ として，次のとおりである．
  - Butterworth の極は $`-\sin\,\theta_k \pm \mathrm{j}\cos\,\theta_k`$ である．偶数次 $`N`$ の Linkwitz–Riley（Linkwitz 1976）は，$`N/2`$ 次の Butterworth の各極を 2 回ずつ持つので，そのローパスとハイパスの和はオールパスになる．
  - リップル $`R`$ dB の Chebyshev I 型の極は $`-\sinh\,\mu\,\sin\,\theta_k \pm \mathrm{j}\cosh\,\mu\,\cos\,\theta_k`$ で，$`\mu = \mathrm{asinh}(1/\varepsilon)/N`$，$`\varepsilon = \sqrt{10^{R/10} - 1}`$ である．減衰 $`A`$ dB の II 型は，零点 $`\pm\mathrm{j}/\cos\,\theta_k`$ と，$`\varepsilon = 1/\sqrt{10^{A/10} - 1}`$ の I 型の極の逆数を持つ．
  - $`[0, 1]`$ でリップル $`A_\mathrm{p}`$ dB，$`1/k`$ から先で減衰 $`A_\mathrm{s}`$ dB の楕円の原型は，Orfanidis の方法による（2006）．$`k_1 = \varepsilon_\mathrm{p}/\varepsilon_\mathrm{s}`$ の次数の方程式 $`NK'/K = K_1'/K_1`$ から，ノームを通して選択度 $`k`$ を求める（$`\log\,q = (\log\,q_1)/N`$）．$`q_1`$ はハーフバンドのノームと同じく Jacobi の $`\lambda`$ から求め（§2.1），$`k`$ は $`q`$ からテータ関数で求める（DLMF 22.2.2）．$`u_i = (2i - 1)/N`$ として，零点は $`\pm\mathrm{j}/(k\,\mathrm{cd}(u_iK, k))`$，極は $`\mathrm{j}\,\mathrm{cd}((u_i - \mathrm{j}v_0)K, k)`$ とその共役で，奇数の $`N`$ ではさらに極 $`\mathrm{j}\,\mathrm{sn}(\mathrm{j}v_0K, k)`$ を持つ．ここで $`v_0 = 2\,\mathrm{asinh}(y)/(\pi N)`$ で，$`y`$ は $`1/\varepsilon_\mathrm{p}`$ を $`k_1`$ の Landen 変換で写したものである．cd と sn は，円関数の値から下降 Landen 変換で求める（DLMF 22.7）．各母数は $`k_{n+1} = k_n^2/(1 + k_n')^2`$ とし，これは $`(1 - k_n')/(1 + k_n')`$ を打ち消しなしに求めたものである．
  - Bessel の極（Thomson 1949）は，$`N`$ 次の逆 Bessel 多項式 $`\theta`$ の根で（DLMF 18.34），double-double での Aberth の反復（Aberth 1973）で求める．多項式は漸化式 $`\theta_k = (2k - 1)\,\theta_{k-1} + s^2\theta_{k-2}`$ で評価する．その項は，単項式の和と違って，根の近くで打ち消し合わない．原型は，0 Hz での群遅延が 1 秒になるように，あるいは Newton 法で 1 rad/s での振幅が $`1/\sqrt{2}`$ になるように正規化する．次数は 25 以下とする．根は次数とともに条件が悪くなり，反復は，25 次までは根を自身の $`2^{-64}`$ 以内に収めるが，30 次では $`2^{-55}`$ より近づかない．
  - ゲイン $`k = \prod_i(-p_i)/\prod_i(-z_i)`$ は 0 Hz での応答を 1 にし，I 型と楕円の偶数次では，さらに通過域の最小値 $`10^{-R/20}`$ を掛ける（$`R`$ はリップル）．積は極と零点を交互に掛けて求めるので，比があふれない限りあふれない．
  - リップルと減衰は $`\log_2(10^{x/10} - 1)`$ を通して扱うので，根とゲインを binary64 で表せる有限の仕様は，どれも原型を持つ．それ以外の仕様は拒む．楕円の仕様に対して次数が高すぎ，選択度が 1 に丸まる場合も拒む．
- **帯域と双一次変換**（`mutos_kernels::iir::transform::sections`）．帯域の端を $`\Omega = 2\,\tan\,\pi f`$ に事前に歪ませ，原型の遮断周波数をそこへ移す．ローパスは $`s \to s/\Omega`$，ハイパスは $`s \to \Omega/s`$，バンドパスは $`s \to (s^2 + \Omega_0^2)/(Bs)`$，バンドストップは $`s \to Bs/(s^2 + \Omega_0^2)`$ で（$`\Omega_0 = \sqrt{\Omega_\mathrm{l}\Omega_\mathrm{h}}`$，$`B = \Omega_\mathrm{h} - \Omega_\mathrm{l}`$），無限遠の零点は 0 か $`\pm\mathrm{j}\Omega_0`$ に移る．次に $`z = (2 + s)/(2 - s)`$ ですべての根を移し，無限遠の零点は $`-1`$ に移る．ゲインは応答を保つように決める．変換は，根とゲインが有限で，複素の根がその共役とともにあり，零点が極より多くない原型だけを受け付ける．
- **根からセクションへの分け方**は，固定の規則とする．複素の極とその共役が 1 つの組になり，実数の極は原点から遠いものから順に 2 つずつ組み，奇数個なら 1 つ残る．零点も同じである．極の組は，単位円に近いものから順に，同じ種類（根が 1 つか否か）の残っている零点の組のうち，根が自身の根に最も近いものを取る．等しく近いものが複数あれば，順序が最初のものを取る．探索は零点の組を根の実部で掃き，同じ根は 1 回だけ見るので，原型の設計では時間がおよそ $`N\,\log\,N`$ で増え，$`N^2`$ では増えない．セクションは，単位円から最も遠い極の組から最も近い組へ並び，最初のセクションがゲインをすべて持つ．各係数は，double-double での根の和または積を 1 回だけ丸めたものである．こうして丸めたセクションの極が単位円の内側に収まらないか，係数が有限でないときは，設計が binary64 で成り立たないので拒む．
- テストは，mpmath（`scripts/iir_references.py`）と比べて，Cookbook の係数とセクションの応答が上界以内にあること，原型の根とゲインが自身の $`2^{-90}`$ 以内（Bessel は $`2^{-60}`$ 以内）にあること，設計の応答が係数の丸めで変わりうる量の以内にあること，整合の設計のセクションが計算とともに求めた上界以内にあることを確かめる．また，各設計が定義を満たすこと（Butterworth と振幅で正規化した Bessel の半電力点，Linkwitz–Riley のクロスオーバーでの半分の振幅，Chebyshev の通過域と阻止域，楕円の両方の帯域の等リップル，Cookbook の $`f_0`$ での値），各構造の係数がセクションの伝達関数を実現すること，そして実行するフィルターが，プロセッサーの持つ命令セットのすべてのレベルで，素朴な実装とビット単位で一致して上の演算を行うこと，double-double での正確な漸化式から上界以内にあること，どの構造でも同じ応答を与えること，入力の分け方とスナップショットによらないこと，規則どおりに状態を 0 にすること，メモリを確保しないことを確かめる．ファズのターゲットは，任意の係数と任意のパラメーターの設計のカスケードと，任意の信号について，同じことを確かめる．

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
- **プランの選択**は，長さだけの関数である（§1）．長さは決まった順で基数に分ける．まず因数 2 を，残りが 4 の冪になるだけの 8 と，2 個以下の 4 に分ける（因数 2 が 1 個か 4 個のときは，最後に 2 を 1 つ使う）．次に，そのほかの素因数を小さい順に取る．因数 2 が 1 個以下のときは，因数 7，5，3 のうち最も大きいものを，ほかのすべての基数より前に置く．最初の基数が，1 つのブロックに入る数の個数になる（下の「並べ方」）ためである．各段は Stockham の自己整列の形で動き，バッファを順に読み書きするので，ビット反転の並べ替えは要らない．
- **バタフライ．** 基数 2，4，8 のものは個別に書く．奇数の基数 $`p`$ は，どれも 1 つの書き方で計算する．入力を対にして，素朴な和の半分の積で済ませる．出力 $`r`$ と $`p - r`$ は $`t_r - \mathrm{j}u_r`$ と $`t_r + \mathrm{j}u_r`$ で，$`t_r = v_0 + \sum_k\cos(2\pi rk/p)\,(v_k + v_{p-k})`$，$`u_r = \sum_k\sin(2\pi rk/p)\,(v_k - v_{p-k})`$ である．$`k`$ は 1 から $`(p - 1)/2`$ まで動く．
- **並べ方．** 複素数は，実部の配列と虚部の配列で受け渡す．そのため逆変換は，前後で 2 つの配列を入れ替えた順変換になる．段と段の間では，$`W`$ 個の実部と $`W`$ 個の虚部を 1 つのブロックにして並べる．長さが 8 で割り切れれば $`W`$ は 8 で，AVX-512 なら 1 本，AVX2 なら 2 本，NEON なら 4 本のベクトルに当たる．バタフライはブロックの中のどの場所にも同じ計算をするので，どの長さのベクトルでも，数を並べ替えずに使え，結果も変わらない．最初の段は，回転因子が 1 で，各バタフライの出力を 1 つのブロックにする．$`W`$ は，最初の基数が 8，7，5 なら 8，4 か 3 なら 4 で，7 個，5 個，3 個の出力で余る場所には 0 を入れる．こうすると，因数 2 の少ない長さでも，ほかの長さと同じベクトルが使える．最初の基数が 2 なら $`W`$ は 2，7 より大きい素数なら 1 である．
- **Bluestein のアルゴリズム**は，7 より大きい素因数を持つ長さで，決まった演算の回数の見積もりがそのほうが軽いとするときに使う（Rabiner，Schafer，Rader 1969）．回数は，4 本のベクトルで数える．ベクトルの演算は，すべての場所に数が入っていてもいなくても同じだけかかるためである．23 以上の素数はこの方法になる．そのバタフライだけでは，1 つのブロックに 1 つの数しか入らないからである．chirp $`w_m = \mathrm{e}^{-\pi\mathrm{j}\,m^2/n}`$ によって変換は畳み込みになり，それを，8 の倍数で，素因数が 2，3，5 だけの，$`2n - 1`$ 以上で最小の長さ $`L`$ の変換で巡回的に計算する．各 $`w_m`$ の位相は，整数 $`m^2 \bmod 2n`$ から正確に取る．
- **実数の変換**は，偶数の長さ $`n = 2h`$ では，長さ $`h`$ の $`z_m = x_{2m} + \mathrm{j}\,x_{2m+1}`$ の複素変換と，それを偶数の部分と奇数の部分に分ける 1 回の処理で計算する．奇数の長さでは，同じ長さの複素変換で計算する．
- **回転因子**は，プランを作るときに double-double で計算する．1 回転の $`k/n`$ の角度を整数の演算だけで 8 分の 1 の円に還元し，その範囲の始めか終わりからの $`\pi/4`$ 以下の角度について，余弦と正弦をテイラー級数で求める．$`n`$ 個のテーブルは，約 $`2\sqrt{n}`$ 個のその値と，それらの積から作る．各回転因子は 1 回だけ丸め，真の値が中点から自身の $`2^{-100}`$ 以内にある場合を除いて，真の値に最も近い binary64 になる．誤差は自身の $`\mu = u\,(1 + 2^{-40})`$ 以下である（$`u = 2^{-53}`$）．libm を使わないので，プランはどのシステムでも同じビットになる．
- **上界：** 各プランは自身の誤差の上界を持つ．オーバーフローしない限り，$`x`$ の変換の計算値 $`\hat{y}`$ は，正確な変換 $`y`$ から 2 ノルムで $`s\,\lVert x\rVert_2 + f`$ 以内にある．$`f`$ は，正規化数より小さいところでの丸めが加えるものの上界である．基数 $`R`$ の段の誤差は，その出力のノルムの $`\eta`$ 以下である．内訳は，回転因子の積（それぞれ $`2u`$ 以内，Jeannerod ら 2017）と，バタフライ（$`c(R)\,u`$ 以内）である．最初の段は，回転因子が 1 なので，バタフライの分だけになる．各段は $`\sqrt{R}`$ 倍のユニタリな写像なので，段の誤差は，変換のノルム $`\sqrt{n}\,\lVert x\rVert_2`$ の $`\varepsilon`$ に重なる（Higham 2002，§24.1）．

```math
\eta = 2u + \mu\,(1 + 2u) + c(R)\,u\,(1 + 2u + \mu\,(1 + 2u)), \qquad \varepsilon = \prod_i (1 + \eta_i) - 1, \qquad s = \varepsilon\,\sqrt{n}
```

- $`c(R)`$ は `scripts/fft_constants.py` が導く．基数 2，4，8 では 1，2，4.615715 で，足し算の各層の誤差の和である．1 つの層は $`\sqrt{2}`$ 倍のユニタリな写像で，出力の各部分を 1 回ずつ丸めるので，誤差は出力の $`u`$ 倍以下である．基数 8 の最後の層では，足し算の半分が，先に丸めた和と $`\sqrt{1/2}`$ との積を加える．binary64 の $`\sqrt{1/2}`$ は真の値の $`0.615715u`$ 以内にあるので，この層の誤差は $`2.615715u`$ 以下である．
- 奇数の基数 3，5，7 では，$`c(p)`$ は 4.163332，5.774946，7.399778 で，バタフライの演算から導く．丸めが丸める値の行列を $`W`$，その誤差が出力に届く道筋の行列を $`G`$ として，$`c(p) = \lVert G\rVert_2\,\lVert W\rVert_2/\sqrt{p}`$ である．それより大きい素数では，Parseval の等式から得る，2 つのノルムの次の上界を使う．2 次の項のために，$`\eta`$ を自身の $`2^{-30}`$ だけ上げる．

```math
\lVert G\rVert_2^2 \le \frac{5p}{2} - 1, \qquad \lVert W\rVert_2^2 \le 2 + \frac{1}{2\,\sin^2(\pi/(2p + 4))} + \frac{p(p - 1)}{4} + \frac{3p}{2}
```

- **Bluestein の上界**は，chirp の積と，長さ $`L`$ の変換の誤差を，畳み込みを通して加える．$`x_m w_m`$ の変換を $`\lVert x\rVert_1 \le \sqrt{n}\,\lVert x\rVert_2`$ で抑えるので，どの入力にも成り立つ代わりに，変換に対して $`\sqrt{n}`$ に比例して大きくなる．**実数の変換の上界**は，複素変換の上界に，偶数と奇数の部分に分ける処理の誤差を加える．
- $`s/(\sqrt{n}\,u)`$ の例：$`n = 1024`$ で 22.2，65536 で 37.5，1000 で 30.9，素数 19 で 22.4．Bluestein のアルゴリズムでは，1009 で 1412，65537 で 23624．
- プランの実行はメモリを確保しない．呼び出し側が作業用のバッファを渡すので，1 つの読み取り専用のプランを複数のノードで共有できる．
- テストは，回転因子を 300 ビットの mpmath の値と比べ（`scripts/twiddle_references.py`），変換を double-double の参照と比べる．参照自体も素朴な和と突き合わせてある．300 までのすべての長さと，それより長い長さ（Bluestein のアルゴリズムを使う素数を含む）で，あらゆる大きさの数と非正規化数について，上界に収まることを確かめる．

### 2.9 プランの初等関数

- 初等関数を使うプランは，それを double-double で計算する（`mutos_kernels::elementary`）．$`2^x`$，$`2^x - 1`$，$`\log_2\,x`$，$`\log_2(1 + x)`$ と，$`x`$ 回転の余弦と正弦で，引数は binary64 と double-double の両方を取る．libm は使わない．その結果はシステムによって違い，精度も定められていないが，プランはパラメーターの関数だからである（§1）．
- 各関数は引数を正確に還元し，級数を double-double で Horner の方法で足す．$`2^x`$ は，$`f = x - \mathrm{round}(x)`$ の $`t = f\,\ln\,2`$ について，$`\mathrm{e}^t`$ をテイラー級数の $`t^{23}/23!`$ まで足す．$`2^x - 1`$ は，$`\lvert x\rvert \le 1/2`$ では同じ級数から最初の項を除いて足し，$`2^x`$ と 1 の打ち消しを避ける．$`\log_2\,x`$ は，$`x`$ の指数と，$`[1/\sqrt{2}, \sqrt{2}]`$ にとった仮数 $`m`$ の $`s = (m - 1)/(m + 1)`$ の $`2\,\mathrm{atanh}\,s`$ から求める．$`m - 1`$ は正確なので，1 に近い $`x`$ でも相対精度を保つ．余弦と正弦は，$`x`$ からそれに最も近い整数と 4 分の 1 回転の倍数を正確に引き，$`\pi/4`$ 以下の角度にする．
- double-double の演算の誤差は，結果に対して次の上界以内にある．和は $`3u^2/(1 - 4u)`$（Joldes，Muller，Popescu 2017），積は $`5u^2/(1 + u)^2`$（Muller と Rideau 2022），binary64 との積と商は $`2u^2`$ と $`3u^2`$（Joldes，Muller，Popescu 2017），2 つの商は $`10u^2 + 2u^3`$（除数の最初の部分による商に，1 から除数の部分の商を引いたものを掛ける），平方根は $`6u^2`$ である．このため，各関数の double-double は真の値から $`u^2`$ の数十倍以内にある．1 回だけ丸めた binary64 の結果は，真の値が中点から自身の約 $`2^{-90}`$ 以内にある場合を除いて，真の値に最も近い binary64 になり，誤差は自身の $`\mu = u\,(1 + 2^{-40})`$ 以下である．正規化数より小さいところでは $`2^{-1074}`$ の個数として 1 回だけ丸め，誤差は $`2^{-1074}`$ 以下である．返す 0 はすべて +0 である．
- テストは，5552 個の引数で関数を 300 ビットの mpmath と比べ（`scripts/elementary_references.py`），binary64 の結果がすべて真の値に最も近い binary64 であること，double-double の結果がすべて上界以内にあることを確かめる．特殊な点と，計算の形が切り替わる境目も確かめる．

## 3. 文献

プランと実行：

- M. Frigo, S. G. Johnson, "The Design and Implementation of FFTW3," *Proceedings of the IEEE*, 93(2), 2005. https://math.mit.edu/~stevenj/papers/FrigoJo05.pdf

多段のハーフバンドフィルター：

- R. E. Crochiere, L. R. Rabiner, "Further Considerations in the Design of Decimators and Interpolators," *IEEE Transactions on Acoustics, Speech, and Signal Processing*, ASSP-24(4), 296–311, 1976. https://web.ece.ucsb.edu/Faculty/Rabiner/ece259/Reprints/105_further%20considerations.pdf
- "Optimizing the Half-band Filters in Multistage Decimation and Interpolation," DSPRelated. https://www.dsprelated.com/showarticle/903/optimizing-the-half-band-filters-in-multistage-decimation-and-interpolation.php
- L. de Soras, HIIR（ポリフェーズのオールパスによるハーフバンドの IIR）． http://ldesoras.free.fr/prod.html#src_hiir
- R. A. Valenzuela, A. G. Constantinides, "Digital Signal Processing Schemes for Efficient Interpolation and Decimation," *IEE Proceedings G*, 130(6), 225–235, 1983. https://doi.org/10.1049/ip-g-1.1983.0044
- J. F. Kaiser, "Nonrecursive Digital Filter Design Using the I₀-sinh Window Function," *Proceedings of the 1974 IEEE International Symposium on Circuits and Systems*, 20–23, 1974（推定の式は MathWorks の `kaiserord` の説明による）． https://www.mathworks.com/help/signal/ref/kaiserord.html
- G. Szegő, "Über einen Satz des Herrn Serge Bernstein," *Schriften der Königsberger Gelehrten Gesellschaft* 5, 59–70, 1928（V. Totik, "Bernstein-Type Inequalities," *Journal of Approximation Theory*, 164(10), 1390–1401, 2012 の (2.1) の形）． https://doi.org/10.1016/j.jat.2012.03.002
- *NIST Digital Library of Mathematical Functions*：§10.25 と §10.37（変形 Bessel 関数），§20.2 と §20.7（テータ関数と Jacobi の虚変換），§22.2（Jacobi の楕円関数とノーム）． https://dlmf.nist.gov/

IIR フィルター：

- R. Bristow-Johnson, "Audio EQ Cookbook," ed. R. Toy, W3C Working Group Note, 2021. https://www.w3.org/TR/audio-eq-cookbook/
- M. Vicanek, "Matched Second Order Digital Filters," 2016. https://www.vicanek.de/articles/BiquadFits.pdf
- S. J. Orfanidis, "Lecture Notes on Elliptic Filter Design," Rutgers University, 2006（アーカイブ）． https://web.archive.org/web/20220626012950/https://www.ece.rutgers.edu/~orfanidi/ece521/notes.pdf
- O. Aberth, "Iteration Methods for Finding All Zeros of a Polynomial Simultaneously," *Mathematics of Computation*, 27(122), 339–344, 1973. https://doi.org/10.1090/S0025-5718-1973-0329236-7
- W. E. Thomson, "Delay Networks Having Maximally Flat Frequency Characteristics," *Proceedings of the IEE, Part III*, 96(44), 487–490, 1949. https://doi.org/10.1049/pi-3.1949.0101
- S. H. Linkwitz, "Active Crossover Networks for Noncoincident Drivers," *Journal of the Audio Engineering Society*, 24(1), 2–8, 1976. https://aes2.org/publications/elibrary-page/?id=2649
- *NIST Digital Library of Mathematical Functions*：§18.34（Bessel 多項式），§22.7（Landen 変換）． https://dlmf.nist.gov/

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
- J.-M. Muller, L. Rideau, "Formalization of Double-Word Arithmetic, and Comments on 'Tight and Rigorous Error Bounds for Basic Building Blocks of Double-Word Arithmetic'," *ACM Transactions on Mathematical Software*, 48(1), 1–24, 2022. https://doi.org/10.1145/3484514
