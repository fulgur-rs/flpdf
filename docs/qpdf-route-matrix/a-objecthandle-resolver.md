# A. ObjectHandle / Resolver — object identity, lazy resolve, ownership, teardown

対象: `QPDF` が持つ object identity（`QPDFObjGen` → `ObjCache`）、lazy resolve の唯一経路
（`QPDFObjectHandle::dereference` → `QPDFObject::resolve` → `QPDF::Resolver::resolve` →
`QPDF::resolve`）、object の生成・置換・交換・削除（`makeIndirectObject` / `replaceObject` /
`swapObjects` / `removeObject`）、および input source の切り離しと `~QPDF` の teardown。
flpdf 側は `crates/flpdf/src/reader.rs`（`Pdf`）/ `crates/flpdf/src/reader/resolver.rs`
（`ResolverCore` / `ResolverHandle`）/
`crates/flpdf/src/object_handle.rs`（`ObjectHandle` と `ObjectValue` は同一ファイル）/
`crates/flpdf/src/pdf.rs`（`Pdf` の struct 定義と `Drop`）が対応面。

**読み方の注意**: 本表の `classification` は「qpdf 責務に至る flpdf の経路が 1 本か」を問う
（README §3）。`docs/qpdf-correspondence.md` の ✅ 行でも、consumer 側に二重経路が残っていれば
ここでは `mixed` / `bridge` になる。

2026-09-06 再監査では、下記で日付を明記した行の実装・残caller・例外境界を更新した。
全行のcaller件数を再集計したものではない。未更新行の数値は元の調査時点の値であり、
着手前にreceiverとtest区画を識別して再計測する。

## qpdf 責務モデル

### state（`QPDF::Members`、`include/qpdf/QPDF.hh:1456-1485`）

resolve に関わる state は 5 つだけで、すべて `Members` の private フィールド。
`Members` は `QPDF` と `ResolveRecorder` のみを friend にする（`include/qpdf/QPDF.hh:1440-1443`）。

| qpdf state | 型 | 役割 |
|---|---|---|
| `m->file` | `std::shared_ptr<InputSource>` | 入力ソース。既定は `InvalidInputSource`（`libqpdf/QPDF.cc:198-203`）で、触ると `std::logic_error`（`libqpdf/QPDF.cc:99-106`）。 |
| `m->xref_table` | `std::map<QPDFObjGen, QPDFXRefEntry>` | og → xref entry。resolve の dispatch 元。 |
| `m->obj_cache` | `std::map<QPDFObjGen, ObjCache>` | **object identity の唯一の正本**。`ObjCache` は `{object, end_before_space, end_after_space}` の 3 フィールドのみ（`include/qpdf/QPDF.hh:868-889`）。 |
| `m->resolving` | `std::set<QPDFObjGen>` | resolve 中の og。`ResolveRecorder` の ctor/dtor が insert/erase する（`include/qpdf/QPDF.hh:980-996`）。 |
| `m->resolved_object_streams` | `std::set<int>` | 展開済み ObjStm 番号。二重展開を防ぐ（`libqpdf/QPDF.cc:1756-1761`）。 |

**この 5 つに `m->deleted_objects`（`include/qpdf/QPDF.hh:1466`）が入らないのは意図的**: これは
`insertFreeXrefEntry`（`libqpdf/QPDF.cc:1186-1192`）が xref 構築中に free 行を記録し、
`insertReconstructedXrefEntry`（`libqpdf/QPDF.cc:1204-1209`）の上書き抑止と `/Size` 整合
warning（`libqpdf/QPDF.cc:694-696`）にだけ使う **xref 構築専用のフィルタ**で、用が済むと
`libqpdf/QPDF.cc:706-708` で「We no longer need the deleted_objects table … to make sure we
never depend on its being set」というコメントとともに clear される（reconstruct 開始時にも
`libqpdf/QPDF.cc:575` で clear）。したがって resolve/identity の state ではなく、**qpdf の
object cache には「削除済み」という永続 tombstone が一切存在しない** — 後述 A2 / A17 の
flpdf側にも永続の削除tombstoneは残さず、canonical resolverのcache cell消去を正本にする。

`ObjCache` に入るのは `std::shared_ptr<QPDFObject>` で、`QPDFObject` は
`std::shared_ptr<QPDFValue> value` 1 本しか持たない薄い indirection
（`libqpdf/qpdf/QPDFObject_private.hh:19-180`）。`QPDFValue` 側に `qpdf` ポインタと `og` が載る
（`libqpdf/qpdf/QPDFValue.hh:149-152`）。**`QPDFValue` の派生に `Reference` は無い** —
`QPDF_Array` / `Bool` / `Destroyed` / `Dictionary` / `InlineImage` / `Integer` / `Name` / `Null` /
`Operator` / `Real` / `Reserved` / `Stream` / `String` / `Unresolved` の 14 種のみ
（`probe: ls $Q/libqpdf/qpdf/QPDF_*.hh → 14 ファイル、QPDF_Reference.hh は無い`）。
「間接参照である」ことは値の種類ではなく **handle の og が非 0 か**
（`QPDFObjectHandle::isIndirect` = `obj != nullptr && getObjectID() != 0`、
`include/qpdf/QPDFObjectHandle.hh:1629-1639`）で表される。未解決状態も専用の値
`QPDF_Unresolved`（`libqpdf/qpdf/QPDF_Unresolved.hh:6-17`）で表され、参照値ではない。

### call order — resolve への経路は 1 本しかない

1. `QPDFObjectHandle` の **すべての型アクセサ**（`getTypeCode` / `asArray` / … / `isNull` /
   `isStream` …）が `dereference()` を通る（`libqpdf/QPDFObjectHandle.cc:240-446`）。
2. `dereference()` は `isInitialized()` を見てから `obj->resolve()` を呼ぶだけ
   （`libqpdf/QPDFObjectHandle.cc:2375-2383`）。
3. `QPDFObject::resolve()` は `isUnresolved()` なら `doResolve()`
   （`libqpdf/qpdf/QPDFObject_private.hh:155-167`）。
4. `doResolve()` は `QPDF::Resolver::resolve(value->qpdf, og)`（`libqpdf/QPDFObject.cc:6-11`）。
5. `QPDF::Resolver` は `friend class QPDFObject` **のみ**を許す nested class
   （`include/qpdf/QPDF.hh:770-781`）。`QPDF::resolve` 自身は private
   （`include/qpdf/QPDF.hh:1031`）。

つまり **`QPDF::resolve` を呼べるのは `QPDFObject` だけ**で、アクセサ経由以外に resolve は起きない。
この非対称の相方が `QPDF::getObject`（`libqpdf/QPDF.cc:1951-1959`）で、コメントが
「This method is called by the parser and therefore must not resolve any objects.」と明記し、
cache に無ければ `QPDF_Unresolved` を **入れるだけ**で handle を返す。
**取得（getObject）は resolve しない / 解決（resolve）はアクセサからしか起きない** が本領域の背骨。

`QPDF::resolve` 本体（`libqpdf/QPDF.cc:1699-1753`）の順序:

1. `isUnresolved(og)` でなければ即 return（`isUnresolved` = 未 cache または cache 値が
   `ot_unresolved`、`libqpdf/QPDF.cc:1860-1870`）。
2. `m->resolving` に og があれば **loop warning** を出し、cache を `QPDF_Null` にして return。
3. `ResolveRecorder rr(this, og)` で `m->resolving` に登録（スコープ離脱で自動 erase）。
4. `m->xref_table` に og があれば entry type で dispatch:
   type 1 → `readObjectAtOffset(true, offset, "", og, a_og, false)`、
   type 2 → `resolveObjectsInStream(entry.getObjStreamNumber())`、
   それ以外 → `damagedPDF(... "has unexpected xref entry type")` を throw。
5. 4 の `QPDFExc` / `std::exception` は **catch して `warn` に落とす**（例外を外に出さない）。
6. なお未解決なら `QPDF_Null` を cache（"PDF spec says unknown objects resolve to the null object"）。
7. 最後に `result->setDefaultDescription(this, og)`。

cache 更新は必ず `updateCache`（`libqpdf/QPDF.cc:1842-1858`）を通る。既存 entry があれば
`cache.object->assign(object)` で **同一 `QPDFObject` の中身を差し替える**（既存 handle が
新しい値を見る）。無ければ新規 `ObjCache` を入れる。

ObjStm 展開（`libqpdf/QPDF.cc:1756-1833`）は、`resolved_object_streams` で二重展開を防ぎ、
stream の `end_before_space` / `end_after_space` を **メンバー全員に配る**。さらに
「xref を再チェックし、実際にここで解決されるものだけを cache する」— append で上書きされた
メンバーは cache しない。

### object 生成・置換・交換・削除

| qpdf | 可視性 | 挙動 |
|---|---|---|
| `makeIndirectObject(oh)` | public（`include/qpdf/QPDF.hh:359`） | 未初期化なら `std::logic_error`。`makeIndirectFromQPDFObject` へ委譲（`libqpdf/QPDF.cc:1890-1897`）。 |
| `makeIndirectFromQPDFObject` | private（`include/qpdf/QPDF.hh:1038`） | `nextObjGen()`（= `getObjectCount()+1`、`libqpdf/QPDF.cc:1872-1880`）で採番し `obj_cache` に直接入れる（`libqpdf/QPDF.cc:1882-1888`）。 |
| `newIndirectNull()` | public（`include/qpdf/QPDF.hh:355`） | `makeIndirectFromQPDFObject(QPDF_Null::create())`（`libqpdf/QPDF.cc:1905-1909`）。 |
| `replaceObject(og, oh)` | public（`include/qpdf/QPDF.hh:384-386`） | indirect / 未初期化なら `std::logic_error`。`updateCache(og, oh.getObj(), -1, -1)`（`libqpdf/QPDF.cc:1985-1993`）。 |
| `swapObjects(og1, og2)` | public（`include/qpdf/QPDF.hh:391-393`） | **先に両方を `resolve` してから** `swapWith`（`libqpdf/QPDF.cc:2284-2291`）。`swapWith` は value と og を交換（`libqpdf/qpdf/QPDFObject_private.hh:121-130`）。 |
| `removeObject(og)` | **private**（`include/qpdf/QPDF.hh:1041`） | xref から erase し、cache 済みなら値を `QPDF_Null` に assign して og を切り、cache から erase（`libqpdf/QPDF.cc:1995-2005`）。 |

**public API としての「削除」は `removeObject` ではない**: `include/qpdf/QPDF.hh:374-382` が
「replacing an object with `QPDFObjectHandle::newNull()` effectively removes the object from the
file」と明記する。`removeObject` は内部専用。

`getAllObjects`（`libqpdf/QPDF.cc:1285-1295`）は `fixDanglingReferences()` →
`obj_cache` 全走査。`fixDanglingReferences`（`libqpdf/QPDF.cc:1256-1269`）は
`m->fixed_dangling_refs` で 1 度きりにし、`resolveXRefTable()`（`libqpdf/QPDF.cc:1239-1254`）が
xref 全 og を resolve する。**`resolveXRefTable` が xref reconstruction を誘発したら false を返し、
`fixDanglingReferences` はもう 1 度だけ回す**（reconstruct 後の xref で再走）。

### error / warning boundary

- **warning に落ちるもの**: resolve 中の loop 検出、resolve 中に投げられた `QPDFExc` /
  `std::exception`（`libqpdf/QPDF.cc:1706-1745`）、ObjStm の `/Type` が `/ObjStm` でない
  （`libqpdf/QPDF.cc:1776-1780`）、型不一致アクセサの `typeWarning`
  （`libqpdf/QPDFObjectHandle.cc:2168-2188`、warn したうえで null / 空を返す）。
- **例外を投げるもの**（`std::logic_error` 系 = 呼び出し側の契約違反）:
  未初期化 handle の indirect 化、`replaceObject` に indirect handle、未初期化 handle の
  dereference（`libqpdf/QPDFObjectHandle.cc:1586-1593`）、`InvalidInputSource` への操作
  （`libqpdf/QPDF.cc:99-106`）、`nextObjGen` の `std::range_error`。
- **`damagedPDF` の throw** は ObjStm 展開など resolve の内側で起き、`QPDF::resolve` の
  catch が warning へ変換する。resolve の外へは出ない。

### teardown

- `closeInputSource()`（public、`include/qpdf/QPDF.hh:166`、実装 `libqpdf/QPDF.cc:277-281`）は
  `m->file` を `InvalidInputSource` に差し替えるだけ。cache は触らない。以後の I/O は
  `std::logic_error`。
- `~QPDF`（`libqpdf/QPDF.cc:215-236`）は **`m->xref_table.clear()` を先に**行い
  （resolve が成功しうる可能性を潰す）、`obj_cache` 全件に `disconnect()` を呼び、
  `ot_null` 以外は `destroy()`（値を `QPDF_Destroyed` の共有インスタンスに差し替え、
  `libqpdf/QPDFObject.cc:13-17`）。これは相互参照する `shared_ptr` の循環を切るための処理で、
  「QPDF が生きている間は絶対にやってはいけない」とコメントが明記する。

2026-09-08（`flpdf-lomd`）: qpdfの `read_xrefStream` は各xref stream objectを
`readObjectAtOffset` でobj_cacheへ読み込んだ後に `processXRefStream` を実行する
（`libqpdf/QPDF.cc:951-962,1640-1686`）。後続revisionがそのObjectRefをfreeまたは
supersedeしても、`getAllObjects` はcache上の履歴objectを保持し、effective xrefの
live viewとは分離される（`QPDF.cc:1239-1295`）。flpdfのcanonical xref parserも
`LoadedXrefState::parsed_xref_streams`へstream handleを渡し、`Pdf`構築後に
`qpdf_parsed_xref_stream_refs`で`live_object_refs`から除外する経路を固定した。
incremental fixtureでは、object 5の履歴xref streamがcanonical cache viewには残り、最新revision
でfreeになった後のcanonical live viewからは消えることをRED/GREENで確認する。

2026-09-09（`flpdf-3yn9.48.22`）: A1/A2/A9/A10/A11/A13/A15/A16/A17/A24 の
facade cache cutoverを完了した。`crates/flpdf/src/cache.rs`、`CacheEntry`、
`Pdf::object_refs`、`Pdf::live_object_refs`、`Pdf::resolved_count`、
`synchronize_cache_with_resolver_xref`、`legacy_resolution_state_synced`、
`qpdf_parsed_xref_stream_refs`、`qpdf_dangling_refs`、`compressed_member_parents`
を削除し、writer/linearization/page-mergeの残consumerは
`ResolverCore::object_cache`をsource-xref keyとunionした private
`Pdf::canonical_object_refs` / `canonical_live_object_refs`へ移行した。
qpdfの完全列挙APIは引き続き`Pdf::get_all_objects`で公開し、歴史的xref streamは
complete cache viewには残し、effective xrefまたはdocument-owned allocationだけを
live viewに含める。`removeObject`後のwriter-local removed setはtombstoneではなく、
compressible walkが返すoperation-local setだけを使用する。

## route matrix

**caller の数え方（本ファイル共通、領域 B/D と同じ規約）**: `rg -n --glob '*.rs' '<pattern>' crates` の
出力から次の 5 種を除いた残りを数える — (a) コメント専用行、(b) 宣言行（`fn`/`struct`/`enum` …）、
(c) `use` 行（**複数行 `use { … }` の継続行を含む**）、(d) `impl <Type>` のヘッダ行、
(e) 文字列リテラル内の言及。型位置での参照（引数型・戻り値型・フィールド型・パターン）は
「呼び出し」ではないが実参照なので数に含める。**prod** = `src/` の非 test 部分、
**test** = `crates/*/tests/` と `mod tests`（＝`#[cfg(test)]` ブロック内）。
ファイル数は **basename ではなく crate 相対パスの一意数**で数える（`plan.rs` のように
同名ファイルが複数ディレクトリにあるため）。

**本領域固有の 2 つの罠**: (1) 領域 D の「モジュール直下の最初の `#[cfg(test)] mod …` より前＝prod」
という単純化は本領域では使えない — `crates/flpdf/src/object_handle.rs` は桁 0 の
`#[cfg(test)] mod X { … }` を **21 個持ち、その間に production コードが挟まる**。ここでは
桁 0 の `#[cfg(test)]` + `mod X {` から桁 0 の `}` までを **各ブロック個別に** test 区画として扱う
（この違いを無視すると `object_handle.rs` の prod が半分近く test に誤計上される）。
`crates/flpdf/src/json/input_tests.rs` は `crates/flpdf/src/json/mod.rs:18-19` で
`#[cfg(test)] mod input_tests;` と gate されているためファイル全体が test。
(2) impl 内の項目単位 `#[cfg(test)]`（`crates/flpdf/src/reader.rs:1328,1336,1587`）はモジュール
test 区画の外にあるので行位置では test 判定されない — 宣言自体が test-only なので該当行は
notes で個別に `prod: 0` と断る。`fuzz/` は別枠で数える（本領域は全行 0 件）。
`crates/flpdf-cli` と `crates/flpdf-qtest-tools`（qpdf の `qpdf/test_driver.cc` 等に対応する
実バイナリ）は prod に数え、後者由来は notes に明記する。caller が 20 を超える行は README §3 に従い、
**再現可能な `rg` コマンドとファイル別件数**で全列挙に代える。

| # | qpdf responsibility owner | qpdf evidence | flpdf current entrypoint | callers (prod / test) | classification | canonical owner | remaining bridge callers / notes |
|---|---|---|---|---|---|---|---|
| A1 | `QPDF::Members::obj_cache`（object identity の唯一の正本） | `include/qpdf/QPDF.hh:1467`、`include/qpdf/QPDF.hh:868-889` | `crates/flpdf/src/reader/resolver.rs::ResolverCore::object_cache`（`BTreeMap<QpdfObjGen, ObjectHandle>`、private） | prod: canonical resolver only / test: 0 | canonical | `crates/flpdf/src/reader/resolver.rs::ResolverCore::object_cache` | `flpdf-3yn9.48.22` で facade cache と bootstrap/provenanceの二重帳簿を撤去し、`flpdf-3yn9.48.78` で key/handle identity を raw `QpdfObjGen` へ揃えた。`ObjectRef` は valid parser/public projection に留まり、source-xref keys と canonical handles は同じ qpdf-shaped document state の view として扱う。 |
| A2 | `QPDF::ObjCache`（`{object, end_before_space, end_after_space}` の 3 フィールド、private nested class） | `include/qpdf/QPDF.hh:868-889` | `crates/flpdf/src/reader/resolver.rs::ResolverCore::object_cache` | prod: canonical resolver only / test: 0 | canonical | `crates/flpdf/src/reader/resolver.rs::ResolverCore::object_cache` | `flpdf-3yn9.48.22` で qpdfにない6状態の `CacheEntry` facade、公開 `cache` module/export、compatibility cacheを削除。offset metadataはcanonical handle slot側に残る。`flpdf-rbja1` では `read_xref` 後の lower generation cleanup（`libqpdf/QPDF.cc:650-725`）も exact raw key で canonical cache から除去し、object 0 の raw row は projectionせず cache に保持する。 |
| A3 | `QPDF::getObject(QPDFObjGen)`（**resolve しない** handle 取得） | `libqpdf/QPDF.cc:1951-1959`、`include/qpdf/QPDF.hh:362-372` | `crates/flpdf/src/reader.rs::Pdf::get_object_handle`（`pub`）→ `crates/flpdf/src/reader/resolver.rs::ResolverHandle::get_object_handle` / `get_object_handle_qpdf_obj_gen`（`pub(crate)`） | `rg -n '\.get_object_handle\(' crates`（facade 経由と resolver 直呼びの合算）prod: 257 (66 files; うち `crates/flpdf-qtest-tools` の driver 群 `test_10_17.rs` 他) / test: 533 | canonical | `crates/flpdf/src/reader/resolver.rs::ResolverHandle::get_object_handle_qpdf_obj_gen` | `Pdf::get_object_handle` は raw `QpdfObjGen` key への 1 行委譲で、`or_insert_with` が qpdf の `if (!isCached(og)) { obj_cache[og] = ObjCache(QPDF_Unresolved::create(...)) }` に 1:1 対応する。`ObjectHandle::object_ref()` は valid indirect-reference projection、`qpdf_obj_gen()` は raw header/cache identityであり、resolve を起こさない契約も守られている。 |
| A4 | `QPDF::resolve(og)`（loop warning → xref type dispatch → catch して warn → null fallback） | `libqpdf/QPDF.cc:1699-1753` | `crates/flpdf/src/reader/resolver.rs::ResolverHandle::resolve_indirect` / `resolve_qpdf_obj_gen`（`DocumentResolver` の impl） | `rg -n --glob '*.rs' '[.:]resolve_indirect\(' crates` → prod: **1**、`crates/flpdf/src/object_handle.rs`（`try_dereference` 内）/ test: existing resolver tests | canonical | `crates/flpdf/src/reader/resolver.rs::ResolverHandle::resolve_qpdf_obj_gen` | `ResolveMark` が qpdf の `ResolveRecorder` と同じ raw `QpdfObjGen` keyを保持する。valid `ObjectRef` 呼び出しは raw identityへ昇格し、generation 65536 の header/cacheも同じ dispatch・catch・null fallbackを通る。 |
| A5 | `QPDFObjectHandle::dereference()` → `QPDFObject::resolve()` → `QPDF::Resolver::resolve` | `libqpdf/QPDFObjectHandle.cc:2375-2383`、`libqpdf/qpdf/QPDFObject_private.hh:155-167`、`libqpdf/QPDFObject.cc:6-11` | `crates/flpdf/src/object_handle.rs::ObjectHandle::try_dereference`（`pub(crate)`、`crates/flpdf/src/object_handle.rs:2586`） | prod: 189 (27 files) / test: 55 | canonical | `crates/flpdf/src/object_handle.rs::ObjectHandle::try_dereference` | 未初期化 handle に対する `Error::Internal("attempted to dereference an uninitialized QPDFObjectHandle")` まで qpdf の `std::logic_error`（`libqpdf/QPDFObjectHandle.cc:1586-1593`）と同文。ここが唯一の resolve 入口であること自体は守られている（A6 も A7 もここへ落ちる）。 |
| A6 | 型アクセサが暗黙に dereference する（`asInteger`/`asDictionary`/`isNull` 等が全て `dereference()` を通る） | `libqpdf/QPDFObjectHandle.cc:240-446` | 2 族が併存: **解決する** `try_*` 族（`crates/flpdf/src/object_handle.rs::ObjectHandle::try_as_integer` 等、`pub(crate)`/`pub`）と、**解決しない** `as_*`/`is_null` 族（`crates/flpdf/src/object_handle.rs::ObjectHandle::as_dictionary` 等、`pub`、`crates/flpdf/src/object_handle.rs:3821-3906`） | 非解決族 prod 合計 679: `as_dictionary` 189 / `is_null` 163 / `as_array` 126 / `as_integer` 74 / `as_name` 53 / `as_string` 53 / `as_real` 21。test 合計 1053。解決族 `try_as_integer` prod: 28 / test: 6 | mixed | `crates/flpdf/src/object_handle.rs::ObjectHandle::try_as_integer`（`try_*` 族） | **本領域最大の二重経路**。qpdf は `asInteger()` も `isNull()` も必ず `dereference()` を通すので、未解決の間接 handle でも正しい型/値を返す。flpdf の `as_*`/`is_null` は doc 自身が "never performs resolution itself" と明記し、未解決の間接 handle に `None`/`false` を返す（`crates/flpdf/src/object_handle.rs:3860-3878`）。同じ handle に対して 2 族が **異なる答え**を返しうるのが mixed の実体。この差を埋めるために呼び出し側が A7 を前置している。2026-09-08（`flpdf-3yn9.48.29`、reader/resolver cohort）: 本領域自身のファイル（`pdf.rs`/`reader.rs`/`reader/resolver.rs`/`reader/file_object.rs`/`cache.rs`）内の A7 前置 caller を全数点検し、`pdf.rs::extension_level_handle`（3 箇所）・`pdf.rs::root_handle`・`reader.rs::remove_security_restrictions`（2 箇所）を `try_as_dictionary`/`try_is_dictionary`/`try_as_integer` へ寄せ、前置していた `self.resolve(...)` を全廃した。あわせて `reader.rs::encrypt_dictionary_handle` の `encrypt.is_null()`（非解決族）を `try_is_null()` に修正 -- qpdf は `m->trailer.hasKey("/Encrypt")`（`libqpdf/QPDF_encryption.cc:729`、resolved-null を absent 扱いする `QPDF_Dictionary::hasKey`)で判定するため、間接参照が null に解決する `/Encrypt` では非解決 `is_null()` が誤答しうる。ただし `engine.rs`の`open_with_repair_mode_as`が`initialize_encryption_inspection`（既に`try_is_null()`を使用）を`authenticate_if_encrypted`より先に必ず呼ぶため、共有 object cache 経由でこの経路は現行の呼び出し順序では到達不能（`/tmp/qpdf-probes/encrypt-resolves-null-clean.pdf` で qpdf 実行環境・flpdf 双方とも修正前後で "File is not encrypted" のまま変化なしと確認済み）。`reader/resolver.rs`/`reader/file_object.rs`/`cache.rs` 自身の prod code には A7 前置 caller が無く（前者の非解決 `is_null()` 3 箇所は resolver 内部の再入回避チェックで、後者の `as_dictionary()` 2 箇所は direct-parse 結果への型観察でどちらも AC の「parserのdirect-only型観察は再入回避契約として保持」に該当）、本 cohort の bridge caller は 0 件になった。次 cohort（`.48.30`〜`.48.33`）の残 caller数は未再計測。2026-09-08（`flpdf-3yn9.48.30`、page/object helper cohort 第1スライス）: `crates/flpdf/src/page_object_helper.rs` の共有継承属性 walk 3 関数（`resolve_attribute_target`/`get_attribute_for_target`/`resolve_inherited_rotate_with_max_depth`、qpdf `QPDFPageObjectHelper::getAttribute` 相当、`libqpdf/QPDFPageObjectHelper.cc:236-247`）の A6/A7 bridge を `try_as_dictionary`/`try_as_name`/`try_is_null` へ寄せた。同ファイルの残りは前スライス後の再計測で `.resolve(` 19 / `resolve_handle`系 9 / `as_x`系 45 / `get_key`系 6（prod のみ、`#[cfg(test)] mod tests` 開始行より前）で、他の page/object helper ファイル（`annotation_object_helper.rs`/`page_splice.rs`/`page_annotation_flatten.rs`/`page_form_xobject.rs` 等）は未着手のまま `flpdf-3yn9.48.70` に切り出した。 2026-09-08（`flpdf-3yn9.48.70`、page/object helper cohort の `annotation_object_helper.rs` 全体）: 同ファイル全9箇所の A6/A7 bridge（`resolved_key`/`get_appearance_stream`/`array_as_rectangle`/`rectangle_from_handle`/`matrix_from_handle`）を閉じ、`rectangle_from_handle`/`matrix_from_handle`/`as_number` は resolve 不要になったため `&mut self` を落として自由関数化した。実装中に「`try_get_key` は受信側 (self) だけを resolve し、返す子 handle 自体は resolve しない」という誤解に基づく regression（`get_appearance_stream` で `ap_sub`/`ap_sub_val` の明示 resolve を誤って削除）を作り込み、`page_annotation_flatten` の既存テスト23件の失敗で検出・訂正した——`try_get_key`/`try_get_keys` 等「self を resolve してから self の値を見る」アクセサと、`try_get_key` のように「self を resolve するが返す子は resolve しない」アクセサを混同しないこと。 2026-09-19（`flpdf-3yn9.48.204`、`job/*.rs` cohort、stale count 訂正）: issue 記載の「`job/page_range.rs`(8)/`job/lifecycle.rs`(6)/`job/overlay.rs`(3)/`json/handler.rs`(1)/`job/page_plan.rs`(1)/`job/json_sections.rs`(1)、計20箇所の A6/A7 bridge」は `.resolve(` 部分文字列一致による誤集計で、実際の内訳は全て非 ObjectHandle: `page_range.rs`/`lifecycle.rs`/`overlay.rs`/`page_plan.rs` の `.resolve(` 計18箇所は数値範囲を解決する `PageRange::resolve(page_count: u32) -> Result<Vec<u32>>`（`job/page_range.rs:96`、`QUtil::parse_numrange` の解決モードに対応、A6/A7 とは無関係）、`json/handler.rs` の1箇所は `Rc`/`Weak` ディスパッチの `HandlerEdge::resolve`（`json/handler.rs:28`、`Weak::upgrade` 相当）、`json_sections.rs` の1箇所は production に bridge が無いことを検証する既存 regression guard `json_section_production_uses_resolving_handle_accessors`（`job/json_sections.rs:1174-1197`）内の文字列リテラル `"pdf.resolve("` 自身。`python3 scripts/qpdf-route-callers.py --symbol resolve --symbol is_null --symbol as_dictionary --symbol as_array --symbol as_integer --symbol as_name --symbol as_string --symbol as_real --symbol get_key --symbol has_key` で6ファイルを再計測しても同じ内訳（`resolve` の prod caller は `overlay.rs`3/`page_plan.rs`1/`json/handler.rs`4、いずれも上記と同一の非 ObjectHandle 呼び出し）で、非解決アクセサ（`as_*`/`is_null`/`get_key`/`has_key`）の ObjectHandle 呼び出しは `job/overlay.rs:725` の `value.is_null()` 1 箇所のみ実在した。これは `PageObjectHelper::get_media_box`/`get_trim_box`（`page_object_helper.rs:504-548` 経由 `get_attribute_for_target`）が返す `ObjectHandle` に対する呼び出しで、両経路とも `copy_if_shared=false`/`copy_if_fallback=false`（overlay.rs の呼び出し引数）では必ず解決済みで返ることを確認した——`get_attribute_for_target` 内の `result.try_is_null()?`（`page_object_helper.rs:2175`）は `&&` の左辺として常に評価されるため `get_attribute` の戻り値は常に解決済みで、`get_trim_box` が `/TrimBox`→`/CropBox`→`/MediaBox` とフォールバックする経路でも各段の `get_attribute` 呼び出しがそれぞれ解決を強制し、`apply_fallback`（`page_object_helper.rs:804-827`）は `copy_if_fallback=false` の場合、その論理和条件の短絡評価により解決済み handle をそのまま素通しする（新規 unresolved handle は生成しない）。観測可能な出力差分は無いが、`page_object_helper.rs` の姉妹アクセサ（`get_crop_box`/`get_bleed_box`/`get_trim_box` はいずれも同じ戻り値に対して `try_is_null()` を明示している）と同じ防御的規約に揃える構造的整合として `try_is_null()?` へ移行した（`job/overlay.rs:725`、テストは同ファイル `mod tests` の `page_box_or_err_rejects_a_page_with_no_media_box_in_its_ancestry`/`page_box_or_err_accepts_a_page_with_a_media_box`）。この6ファイルの production コードは以上で A6/A7 bridge callers が 0 件と確認できたが、A6 行の canonical 化には受け入れ基準が要求する crate 全体での bridge-caller-zero が必要で、まだ満たされない。**2026-09-19 訂正**: ここは当初 `as_dictionary` 189 / `as_array` 126 を挙げていたが、それは同じ行の「非解決族 prod 合計 679」列の値で、`is_null` の 74 だけ script 由来という混成だった。`python3 scripts/qpdf-route-callers.py --root . --symbol as_dictionary --symbol as_array --symbol is_null` を本コミットで実行した値は `as_dictionary` prod 39（17 ファイル）/ `as_array` prod 43（22 ファイル）/ `is_null` prod 74（33 ファイル）。以降この段落は script の集計方法に統一する（679 列は別方法の既存値なのでこの PR では触らない）。crate 全体の残 cohort 洗い出しは follow-up（`flpdf-3yn9.48.208`）に切り出した。 2026-09-23（`flpdf-3yn9.48.208.1`）: `writer/plain/body.rs` の production `as_dictionary` 4件と `as_array` 5件を resolving `try_as_*` へ移行。`qpdf-route-callers.py` の fresh workspace inventory（production 260件、`flpdf-qtest-tools` を含む）は `as_dictionary` 32/15 files, `as_array` 32/20, `as_integer` 20, `as_name` 25, `as_string` 46, `as_real` 16, `is_null` 75, `get_key` 11, `has_key` 3。A6 は mixed のままで、残callerは親 `flpdf-3yn9.48.208` の対象。 2026-09-24（`flpdf-3yn9.48.208.2`）: `flpdf-qtest-tools/src/clean.rs` の `as_array` 1 / `as_dictionary` 1 / `get_key` 2 / `has_key` 2 を resolving accessor へ移行し、このファイルの対象 production caller は 0。fresh workspace inventory（`flpdf-qtest-tools` 含む）は合計 254: `as_dictionary` 31 / `as_array` 31 / `as_integer` 20 / `as_name` 25 / `as_string` 46 / `as_real` 16 / `is_null` 75 / `get_key` 9 / `has_key` 1。A6 は mixed のまま。 **2026-10-03（`flpdf-3yn9.48.208.28`）**: `writer/encrypted_strings.rs::write_encryption_dictionary_handle` の `/Encrypt` dictionary と encryption string value の読み出しを resolving `try_as_dictionary` / `try_as_string` に移行。fresh workspace inventory（`qpdf-route-callers.py`、`flpdf-qtest-tools` 含む）: `as_dictionary` 15 / `as_array` 13 / `as_integer` 9 / `as_name` 16 / `as_string` 28 / `as_real` 13 / `is_null` 56 / `get_key` 0 / `has_key` 0、production 合計 150。これは構文上の caller 数で、個別 receiver の到達可能性を判定するものではない。A6 は他の production caller が残るため mixed のまま。 **2026-12-18 (qpdf 11.9.0 gap FLPDF-25)**: the public `as_boolean`/`as_real`/`as_name`/`as_string`/`as_integer`/`as_array`/`as_dictionary`/`is_null` now dereference first, as every `QPDFObjectHandle` accessor does (`libqpdf/QPDFObjectHandle.cc:240-446`); a failed resolution reads as the wrong type and the `try_*` family still propagates it. The previous non-resolving reads are renamed to the crate-private `peek_*` family (`crates/flpdf/src/object_handle.rs::ObjectHandle::peek_as_name` etc.) and every existing crate-internal caller was moved to it mechanically, so internal behavior is unchanged (qtest 2762 ordinary passes, same failing set as before). `peek_*` corresponds to qpdf code that inspects the underlying `QPDFObject` without dereferencing (for example `obj->getTypeCode()` in `QPDFParser::fixMissingKeys`, `libqpdf/QPDFParser.cc:447-453`, which is why the parser must not resolve there: resolving produced a spurious `loop detected resolving object` warning on qtest `specific-bugs` issue-119). Public consumers now see one resolving family; the remaining A6 work is a per-call-site audit moving internal `peek_*` callers that port a `QPDFObjectHandle` accessor onto the resolving methods. |
| A7 | `QPDF::resolve` は `QPDFObject` 内部だけが呼ぶ private resolver（public な明示 handle resolver は無い） | `include/qpdf/QPDF.hh:770-781,1031`; `libqpdf/QPDF.cc:1699-1753` | 通常 route: `ObjectHandle::try_dereference` → `ResolverHandle::resolve_qpdf_obj_gen`; qtest-driver 例外だけ `Pdf::resolve` を hidden feature route として保持 | 非 qtest: prod 0 / test 0; qtest-driver の直接 caller は別 qtest session の例外として除外 | canonical | `crates/flpdf/src/object_handle.rs::ObjectHandle::try_dereference` | `Pdf::resolve` / `Pdf::resolve_handle` の通常 build facade は撤去済み。
| A8 | `QPDFObjectHandle::getKey` / `hasKey` は receiver を dereference し warning + null/false fallback または例外を返す | `libqpdf/QPDFObjectHandle.cc:965-1015,2168-2189` | 通常 route: `ObjectHandle::try_get_key` / `try_has_key`; `get_key` / `has_key` は qtest-driver hidden feature exception のみ | 非 qtest: prod 0 / test 0; qtest-driver の直接 caller は別 qtest session の例外として除外 | canonical | `crates/flpdf/src/object_handle.rs::ObjectHandle::try_get_key` / `try_has_key` | panic convenience は通常 build から撤去し、warning/error は fallible accessor から伝播する。
| A9 | `QPDF::getAllObjects`（`fixDanglingReferences` → `obj_cache` 全走査） | `libqpdf/QPDF.cc:1239-1269,1285-1295` | `crates/flpdf/src/reader.rs::Pdf::get_all_objects`（`pub`） | prod callers は writer/rewrite_renumber.rs、document_json.rs、reader.rs、qtest-tools の driver / renumber / metadata。全件数は今回未再集計 | canonical | `crates/flpdf/src/reader/resolver.rs::ResolverHandle::get_all_objects` | `.48.20`で履歴trailer参照の未解決登録をopen境界へ移し、Pdfに保持していた参照集合とgetAllObjectsのlate mint/eager resolveを撤去した。`Pdf::get_all_objects` は raw `QpdfObjGen` key の canonical cache walk を直接委譲し、page-merge の preserve seed も `canonical_live_object_handles` で同じ raw identity を保持する。`ObjectRef` を要求する writer/public projection は別の明示的な境界で narrowed される。`flpdf-rbja1` では `read_xref` が除去した lower generation を cache からも消し、raw object-zero row を `obj:0 0 R` として列挙する。 |

| A10 | 同じ `obj_cache` の列挙（qpdf は `getAllObjects` 1 本のみ） | `libqpdf/QPDF.cc:1285-1295` | private `Pdf::canonical_object_refs` / `Pdf::canonical_live_object_refs`; public complete boundary `Pdf::get_all_objects` | prod: canonical views only / test: integration helpers use `get_all_objects` | canonical | `crates/flpdf/src/reader/resolver.rs::ResolverHandle::all_object_handles`（A9） | `.48.22` で qpdfにない `object_refs` / `live_object_refs` / `resolved_count` のfacade APIとcache mergeを削除。complete viewはcanonical cache keys、live viewはeffective xrefまたはdocument-owned allocationを使う。`flpdf-rbja1` の JSON v2 回帰で、active generation だけ（`4 1`）を残し、raw object-zero identity（`0 0`）を落とさないことを qpdf 11.9.0 と確認する。 |
| A11 | `QPDF::getObjectCount` / `QPDF::nextObjGen` | `libqpdf/QPDF.cc:1271-1283,1872-1880` | `ResolverHandle::get_object_count` / `next_obj_gen` と `Pdf::get_object_count` / `Pdf::next_obj_gen` | `python3 scripts/qpdf-route-callers.py --symbol get_object_count --symbol next_obj_gen`: `get_object_count` prod 7 (6 files: writer.rs ×2, document_json.rs, job/page_merge.rs, reader.rs, reader/resolver.rs, writer/object_streams/eligibility.rs) / test 10; `next_obj_gen` prod 4 (3 files: reader/resolver.rs ×2, nntree.rs, reader.rs) / test 4 | canonical | `crates/flpdf/src/reader/resolver.rs::ResolverHandle::next_obj_gen` | `.48.20`で`Pdf::get_object_count`はcanonical cache-key最大値に委譲し、列挙によるidentity更新を除いた。public makeIndirect factoryも`next_obj_gen`へ統一済み。`flpdf-3yn9.48.171` で判明: `.48.22`時点で「legacy混じり`object_refs()`を使う」としていたこの行の前提は、`27d0caf02`（2026-09-14、`fix(cli): apply transformations before JSON output`）の時点で既に stale だった——同コミットが `page_annotation_flatten.rs::add_content_stream` を最後の production consumer として `Pdf::new_stream_with_data`（qpdf の `QPDF::newStream(std::string)`）へ移し、`next_available_object_ref` 自体を `#[cfg(test)]` gate した。`object_refs()` はそれ以前の `.48.22`（facade cache cutover）で既に削除済みで、`next_available_object_ref` の実装はその時から `self.resolver.next_obj_gen()` への 1 行委譲のみだった。残っていたのは、production 非公開の `#[cfg(test)]` facade `next_available_object_ref` が、production にも公開されている同一委譲の `Pdf::next_obj_gen`（`nntree.rs:1422` の `QPDF::nextObjGen()` 呼び出しコメント参照）と完全に重複していた点のみ。本 issue でこの重複 `#[cfg(test)]` facade を削除し、唯一の test consumer（`embedded_files.rs`, `job/attachment_list.rs`）を `Pdf::next_obj_gen` へ直結した。`Pdf::get_object_count` / `Pdf::next_obj_gen` はいずれも `ResolverHandle` の同名メソッドへの 1 行委譲で、二重経路は残らない。 |
| A12 | `QPDF::makeIndirectObject` → `makeIndirectFromQPDFObject`（`nextObjGen` で採番し `obj_cache[next]` に **同じ `shared_ptr` を** 入れる） | `libqpdf/QPDF.cc:1890-1897`、`libqpdf/QPDF.cc:1882-1888` | `crates/flpdf/src/reader.rs::Pdf::make_indirect_object_handle`（`pub`）と `crates/flpdf/src/reader.rs::Pdf::make_indirect_from_object_handle`（`pub`）→ `crates/flpdf/src/reader/resolver.rs::ResolverHandle::make_indirect_from_object_handle`（`pub(crate)`） | public make_indirect_object_handle: prod 31 (14 files) / test 89。両public factoryは同じresolver ownerへ委譲 | canonical | `crates/flpdf/src/reader/resolver.rs::ResolverHandle::make_indirect_from_object_handle` | `.48.20`でpublic clone allocatorを撤去。initialized guard → canonical nextObjGen → 同じQObjectをcache登録 → shared ValueIdentityを更新する。indirect/reserved/destroyedと別document入力も受け付け、解決・tree claim・子再帰を行わない。cache lookup/列挙は要求keyにidentityを戻す。`make_indirect_object_owner_tests.rs`とC++ oracle probesでalias、共有replacement、採番上限、履歴trailer参照の採番、writer出力のgolden byte一致を検証。 |
| A13 | `QPDF::removeObject`（private。xref erase → cache値をnullにassign → og解除 → cache erase） | `libqpdf/QPDF.cc:1995-2005`, `include/qpdf/QPDF.hh:1041` | `crates/flpdf/src/reader/resolver.rs::ResolverHandle::remove_object` | facade `crates/flpdf/src/reader.rs::Pdf::remove_object_handle` は production eligibility walkから1件、resolver unit testsから到達 → resolver prod: 1 / test: 2、facade prod: 1 / test: 2 | mixed | `crates/flpdf/src/reader/resolver.rs::ResolverHandle::remove_object` | canonical primitive自体はqpdfのprivate責務を持つ。`compressible_objgens_qpdf_plan` がqpdfのstale-generation分岐でこのprimitiveを実行し、保持aliasをdirect null化する。残るmixed部分はtest facadeと、qpdfに無いflpdf側の検証用入口であり、primitiveとその意味を検証するtestは保持する。`.46` でhandle-retaining variantは撤去済みで、**現在のcanonical removalがog/identityを保持するという旧probe前提は誤り**。**2026-09-19 追記（`flpdf-3yn9.48.205`）**: 依頼元 issue は `default_xref_entries` を「未文書化の第2 xref map」として撤去候補に挙げていたが、この前提は stale と判明した。`default_xref_entries` は `resolver.rs:456-462` で qpdf の `m->xref_table[og]`（`operator[]`、`QPDF.cc:1823`。ObjStm ヘッダ検査中に type-0 の transient row を default-construct する副作用）を明示的に引用して既に文書化されており、`m->xref_table` という**単一の** qpdf map を flpdf が「live な type-1/2 row（`raw_source_xref_entries`）」と「transient type-0 row（`default_xref_entries`）」の互いに排他な 2 集合へ分割した結果である（og は常にどちらか一方にしか存在しない）。したがって `remove_object` が両方から erase するのは qpdf の `m->xref_table.erase(og)` 1 行への忠実な翻訳であり、第 3 の経路ではない — 撤去も marker も不要、**mixed の分類自体もこの理由では変わらない**（mixed は上記の test facade 二重 entry によるもので、default_xref_entries の扱いとは無関係）。一方、残り 2 つの除去は qpdf に対応物のない flpdf 固有 bookkeeping で、本 issue で `// qpdf-deviation` marker を追加した: (1) `default_xref_warnings`（default row の warning 配信済みフラグ。`discard_cached_generations` は既にこれを clear していたが `remove_object` は漏れていた——object 0 の default row が除去後に再生成されるとqpdfなら再度出す warning が抑制される regression で、`remove_object_clears_default_xref_warning_delivery_bookkeeping` テストで RED→GREEN 確認・mutation 検証済み。production caller（`page_merge.rs:195`/`eligibility.rs:216`）はいずれも object 0 を渡さないため両方とも現状 unreachable だが、primitive 自体の正しさとして修正した）、(2) `allocated_object_refs`（`flpdf-uwn0` で既に確立された allocation provenance。書込み側は A16/A17 で既に marker 済みで、この除去側は今回追加した対称な cleanup）。 |
| A14 | public な「オブジェクト削除」は `replaceObject(og, newNull())`（`removeObject` は内部専用） | `include/qpdf/QPDF.hh:374-382`、`include/qpdf/QPDF.hh:384-386` | A16 の `crates/flpdf/src/reader.rs::Pdf::replace_object`（`pub`）→ `crates/flpdf/src/reader/resolver.rs::ResolverHandle::replace_object` | `delete_object` の production/test caller は 0（`scripts/qpdf-route-callers.py --symbol delete_object --expect-zero`） | canonical | `crates/flpdf/src/reader/resolver.rs::ResolverHandle::replace_object` | `.46` で flpdf 固有の `Pdf::delete_object` とその consumer/test callers を撤去した。signature value stripping は qpdf と同じく `/V` を外すだけで signature dictionary を eager delete せず、明示的な null replacement が必要な test は public `replace_object(og, ObjectHandle::null())` を使う。 |
| A15 | （qpdf に対応物なし） | qpdf source/include に object-cache synchronization は存在しない | 削除済み（`synchronize_cache_with_resolver_xref` / `legacy_resolution_state_synced`） | prod: 0 / test: 0 | canonical | none | `.48.22` で二重cacheのrecovery synchronizationと `refs_after_xref_recovery` を撤去。recovery後のxrefはResolverCoreの同じsource table/cacheが直接正本になる。 |
| A16 | `QPDF::replaceObject(og, oh)`（indirect/未初期化を `std::logic_error` で拒否 → `updateCache(og, obj, -1, -1)`） | `libqpdf/QPDF.cc:1985-1993`、`libqpdf/QPDF.cc:1842-1858` | `crates/flpdf/src/reader.rs::Pdf::replace_object`（`pub`）→ `crates/flpdf/src/reader/resolver.rs::ResolverHandle::replace_object`（`pub(crate)`） | `scripts/qpdf-route-callers.py --symbol replace_object`: prod 15 (9 files) / test 177 | mixed |`crates/flpdf/src/reader/resolver.rs::ResolverHandle::replace_object` | `flpdf-6ik2q.3`でrecursive ownership walkを撤去。qpdfと同じindirect/uninitialized predicateを置換前に評価し、`Error::Internal`で同じメッセージを返す。foreignなdirect値・子孫はcopyせず保持する。`flpdf-6ik2q.4`でreplacement自身のdescription/parsed offsetも保持済み。末尾の`record_allocated_object`は残るためmixedを維持。 |
| A17 | `QPDF::swapObjects(og1, og2)`（**先に両方 resolve** → `swapWith` で value と og を交換） | `libqpdf/QPDF.cc:2284-2291`、`libqpdf/qpdf/QPDFObject_private.hh:121-130` | `crates/flpdf/src/reader.rs::Pdf::swap_objects`（`pub`）→ `crates/flpdf/src/reader/resolver.rs::ResolverHandle::swap_objects`（`pub(crate)`） | prod: 3 (reader.rs `:1555`、`crates/flpdf-qtest-tools` driver/test_10_17.rs `:295`,`:323`) / test: 7 | mixed | `crates/flpdf/src/reader/resolver.rs::ResolverHandle::swap_objects` |**2026-09-19 訂正（`canonical` 化を撤回）**: `ResolverHandle::swap_objects`（`reader/resolver.rs:1974-1990`）は末尾で `record_allocated_object` を呼び `allocated_object_refs` を更新する（コメント自身が writer の live view 補償だと認めている）。**qpdf の `QPDF::swapObjects`（`QPDF.cc:2284-2291`）は `resolve` / `resolve` / `swapWith` の 3 行のみ**で、この副作用に対応物がない。§3 の 1:1 条項を満たさないため `mixed`。 A16 と同型で `flpdf-3yn9.48.172` の再監査対象。空のremoved-ref集合へのremoveは `.48.21` で撤去済み。旧稿が挙げていた `CacheEntry::Deleted`/`Missing`/`Reserved` の tombstone を手で消す分岐は、当時の `crates/flpdf/src/cache.rs`（`CacheEntry` enum の定義元）ごと `flpdf-3yn9.48.22` で完全に削除されている——現在の `crates/flpdf/src/reader.rs`/`reader/resolver.rs` に `CacheEntry` 型は存在せず（`ObjectCacheEntry` 構造体のみ）、旧稿が引用していた `reader.rs:1432-1450` は現在無関係なコードを指す。tombstone 分岐自体はこの経緯で消滅したが、上記の `record_allocated_object` 呼び出しは残っており、`flpdf-3yn9.48.172` で `ResolverHandle::swap_objects`（`replace_object` も同様）の本体に `// qpdf-deviation-start`/`-end` marker を追加し、CLAUDE.md 逸脱分類 (C) の記載義務（モジュール doc + `docs/qpdf-correspondence.md` の `flpdf-uwn0` 追記 + コード側 marker）を満たした。`replace_object_generation_replacement_matches_qpdf_tombstone_lifetime`（`crates/flpdf/src/reader/resolver.rs`）が、qpdf に永続 tombstone が無いのと同じ寿命で canonical cache が振る舞うことを検証する。 |
| A18 | （qpdf に対応物なし。qpdf の writer は `obj_cache` を走査するだけで dirty bit を持たない） | `probe: rg -ni 'dirty' /home/ubuntu/.cache/flpdf/qpdf-11.9.0/libqpdf /home/ubuntu/.cache/flpdf/qpdf-11.9.0/include → 0 hits`、`include/qpdf/QPDF.hh:1467`（obj_cache のみ） | 削除済み。`crates/flpdf/src/reader.rs` の dirty API と `crates/flpdf/src/pdf.rs` の dirty set は撤去され、mutation は共有 canonical handle graph を直接更新する | dirty tracking symbol scan: prod 0 / test 0（`crates/flpdf/src`、`crates/flpdf-cli/src`、`crates/flpdf-qtest-tools/src`）。writer は `ResolverCore::object_cache` の live handles を直接走査する | canonical | absent | `flpdf-3yn9.48.24` で qpdf に存在しない dirty bookkeeping と全 caller を撤去。`QPDF::replaceObject` は共有 cache value を更新し（`libqpdf/QPDF.cc:1986-1993`）、`QPDFWriter` は cache を直接準備・列挙する（`libqpdf/QPDFWriter.cc:2036-2195,2909-2915`）。既存の mutation/output 回帰テストと route contract で、明示通知なしの live graph 観測を固定した。 |
| A19 | `QPDF::closeInputSource`（`m->file` を `InvalidInputSource` に差し替えるだけ。cache は触らない） | `libqpdf/QPDF.cc:277-281`、`include/qpdf/QPDF.hh:162-166`、`libqpdf/QPDF.cc:99-106` | `crates/flpdf/src/pdf.rs::Pdf::close_input_source`（`pub`）→ `crates/flpdf/src/reader/resolver.rs::ResolverHandle::close_input_source`（`pub(crate)`、`crates/flpdf/src/reader/resolver.rs:2558`） | `rg -n 'close_input_source\(' crates` の宣言 2 行を除いた prod 2: `Pdf::close_input_source` の外部呼び出しは `crates/flpdf-qtest-tools/src/driver/test_72_79.rs:276` の 1 件のみ、もう 1 件は `crates/flpdf/src/pdf.rs:227` の canonical への委譲 / test: 2 (reader.rs `:2280`, resolver.rs `:7102`) | canonical | `crates/flpdf/src/reader/resolver.rs::ResolverHandle::close_input_source` | `Pdf::close_input_source` は resolver の差し替えに加えて `set_input_source_stay_open(false)` を呼ぶ（`crates/flpdf/src/pdf.rs:226-229`）。これは qpdf の `ClosedFileInputSource::stayOpen` を持つ file source が `m->file` 置換で最後の owner を失う挙動の再現で、doc に理由が明記されている（同 `:218-225`）。逸脱ではなく `shared_ptr` reset 相当の補完。 |
| A20 | `QPDF::~QPDF`（`xref_table.clear()` → `obj_cache` 全件 `disconnect()` → `ot_null` 以外は `destroy()`） | `libqpdf/QPDF.cc:215-236`、`libqpdf/QPDFObject.cc:13-17`、`libqpdf/qpdf/QPDFObject_private.hh:19-180` | `crates/flpdf/src/pdf.rs::Pdf::drop`（`impl Drop for Pdf`）→ `crates/flpdf/src/reader/resolver.rs::ResolverHandle::disconnect_all` | `disconnect_all(` prod: 3（`crates/flpdf/src/pdf.rs`、`crates/flpdf/src/job/lifecycle.rs`、宣言元 `crates/flpdf/src/reader/resolver.rs`）/ test: 1。`.disconnect()` prod: 1（`disconnect_all` 内）/ test: 26（全て object_handle.rs） | canonical | `crates/flpdf/src/reader/resolver.rs::ResolverHandle::disconnect_all` | `ObjectHandle::disconnect` 自体は qpdf の `disconnect()`+`destroy()` の組を `ot_null` を `destroy` しない条件込みで再現しており正確。`.48.15.1` で canonical `disconnect_all` は `source_xref_entries.clear()` を先に実行してから canonical object cache の handle を disconnect/destroy し、qpdf の clear-before-disconnect 順序（`QPDF.cc:215-236`）を揃えた。2026-09-18（`flpdf-3yn9.48.151`、owner-less bootstrap parser 撤去）**: owner-less bootstrap cache の第 2 の teardown walk（旧 `xref.rs::BootstrapCache` の `Drop`）がその機構ごと消え、qpdf と同じく teardown walk は 1 本になった**。`disconnect` は `slot.object_ref.is_none()` で **早期 return する**（`crates/flpdf/src/object_handle.rs:2540-2542`）ので `slot.resolver` を残す経路が形式上あるが、それが起きるのは (a) 直接 handle — `try_dereference` は `object_ref` が無い時点で `Ok(())` を返すので resolve 経路自体が無い、(b) 既に 1 回 disconnect 済みの handle — その 1 回目で `resolver` は `None` になっている、の 2 つだけで、いずれも「teardown 後に resolve が成功する」窓にはならない。 |
| A21 | 「間接参照である」ことは値の種類ではなく handle の og が担う（`QPDFValue` 派生に `Reference` は無い） | `include/qpdf/QPDFObjectHandle.hh:1629-1639`、`probe: ls $Q/libqpdf/qpdf/QPDF_*.hh → Array/Bool/Destroyed/Dictionary/InlineImage/Integer/Name/Null/Operator/Real/Reserved/Stream/String/Unresolved の 14 ファイルのみ、QPDF_Reference.hh は無い` | `crates/flpdf/src/object_handle.rs::ObjectValue`（`pub(crate)`、宣言は `crates/flpdf/src/object_handle.rs:1458`） | `ObjectValue::Reference` 参照は 3 件のみで、いずれも **不在を保証する guard か説明コメント**（`crates/flpdf/src/json_inspect.rs:19` のコメント、`crates/flpdf/tests/final_object_model_route_tests.rs:47,97`）→ prod: 0 / test: 2 | canonical | `crates/flpdf/src/object_handle.rs::ObjectValue` | **背景情報の訂正**: 依頼文と `docs/qpdf-correspondence.md` §1 は `ObjectValue::Reference` を「削除予定」として扱うが、**すでに削除済み**で `crates/flpdf/tests/final_object_model_route_tests.rs` が再導入を禁じている。同様に `resolve_to_terminal*` は `probe: rg -n 'resolve_to_terminal' crates --glob '*.rs' → 0 hits` で存在せず、`Pdf::resolve_handle` の doc も「the canonical value model has no reference-as-value variant」と明記する。`Unresolved`/`Reserved`/`Destroyed` の 3 sentinel も qpdf の同名 value 型に 1:1 対応。**この行は経路ではなく値型の行**である — entrypoint 欄が指すのは呼び出し口ではなく `ObjectValue` という型そのもので、`ObjectValue::Reference` と `resolve_to_terminal*` が実際に消えていることを確認するために記録している。したがって `canonical` の定義（唯一の正本であり cite した qpdf code と 1:1）は **型レベルで**適用される: flpdf の値ファミリが qpdf の `QPDFValue` 派生 14 種と 1:1 で、参照を表す第 15 の variant を持たない、という意味。 |
| A22 | （qpdf に対応物なし。qpdf は live input source を読む） | `libqpdf/QPDF.cc:1360-1398,1541-1697` | 削除済み（旧 `resolver.rs` の `read_window`/`read_to_owned`） | prod: 0 / test: 0 | canonical | absent | 2026-09-08（`.44`）: `read_window`/`read_to_owned` の外部 caller（`qtest_read_source_object_with_retry`/`parse_source_file_object_at` 経由で `driver/test_0_1.rs` へ辿り着いていた分）が `try_get_parsed_offset()` の生成時キャプチャへの置換（E27 参照）で 0 になった。2026-09-08（`.25`）: 残っていた内部 caller（`qtest_read_source_object_with_retry`/`object_body_start_within`/`parse_source_file_object_at`/`parse_source_file_object_handles`/`SourceFramingHandles`）ごと `read_window`/`read_to_owned`/`BULK_READ_CHUNK` を撤去した。qpdf に対応物のない補助経路が丸ごと消えたため canonical（absent）に区分し直す。 |
| A23 | （qpdf に対応物なし。dictionary key は `/` 付き decoded name） | `libqpdf/QPDFParser.cc:464`, `libqpdf/QPDF_Name.cc:27-49`、stream-filter ownerは`libqpdf/SF_FlateLzwDecode.cc:22-73` / `libqpdf/QPDF_Stream.cc:33-50` | `crates/flpdf/src/object_handle.rs::canonical_dictionary_key` | `legacy_dictionary_key` の実呼出 prod: 0 / test: 0。canonical_dictionary_key は prod 22 / test 2 で、parser.rs:721,835 は raw-byte warning へ移行し、writer/object.rs と stream_filter.rs は`.48.35`/`.48.36`で移行済み。 | canonical | `crates/flpdf/src/object_handle.rs::canonical_dictionary_key` | 旧 `Object` / `Dictionary` と `legacy_dictionary_key` は削除済み。qpdf parserはdecoded slash-prefixed keyをwarningへそのまま連結し、この warning route は `QPDF_Name::normalizeName` を呼ばない（unparse/JSON と writer name emission の表現責務は各 owner に残る）。raw key、warning detail、contextless QPDFExc は parser の byte-preserving diagnostic transport で保持する。 |
| A24 | `QPDF::resolveObjectsInStream`（`resolved_object_streams` で二重展開防止、xref 再チェックで上書き済みメンバーを cache しない） | `libqpdf/QPDF.cc:1756-1833`（早期 return + insert は `:1758-1761`） | `crates/flpdf/src/reader/resolver.rs::ResolverHandle::resolve_object_stream_with_failure_kind`（本行の 2 つの不変条件の**両方**を実装する owner。二重展開防止は guard state `ResolverCore::resolved_object_streams`（`BTreeSet<u32>`、private）が担い、xref 再チェックによる上書き済みメンバーの除外は同メソッド `:2786-2801` が担う。2026-09-19 訂正: 旧記載は guard state のフィールドだけを owner にしており、行が謳うもう一方の不変条件を強制できない状態を指していた。唯一の書き込みは `resolve_object_stream_with_failure_kind` 内の `insert` で、戻り値 `false`（既に解決済み）なら即 `Ok(())` を返す） | `rg -n --glob '*.rs' 'resolved_object_streams' crates` → prod: 3 (1 file, `crates/flpdf/src/reader/resolver.rs`：struct 初期化 2 箇所＋`resolve_object_stream_with_failure_kind` 内の 1 箇所) / test: 0 | canonical | `crates/flpdf/src/reader/resolver.rs::ResolverHandle::resolve_object_stream_with_failure_kind`（二重展開防止の guard state `ResolverCore::resolved_object_streams` と、xref 再チェック `:2786-2801` の両方をこのメソッドが実装する） | **再分類（本 issue、`flpdf-3yn9.48.173`）**: 旧 facade `compressed_member_parents` provenance map（旧 `crates/flpdf/src/pdf.rs:136`）は本ファイル 154-161 行の cutover note が記す通り `flpdf-3yn9.48.22` で既に削除済みで、`rg -n 'compressed_member_parents' crates` は 0 hits（`docs/qpdf-route-matrix/README.md:1017-1026` の記録とも一致）。この行が「facade 側に残る」と記していたのは、`.48.22` 後に本行だけ再分類が漏れていた stale な記述だった。ObjStm 二重展開防止は canonical `resolved_object_streams` 1 本に統合済みで、qpdf の `resolveObjectsInStream` に 1:1 対応するため mixed ではなく canonical に改める。 |

### A4 persistent loop-null cache (`flpdf-64dx9`, 2026-09-17)

`QPDF::resolve` の loop branch は warning 後に requested `obj_cache` slotを nullへ
更新し、外側の `readObjectAtOffset` は parse結果を `isUnresolved(og)` が真のときだけ
cacheする（`libqpdf/QPDF.cc:1639-1714`）。flpdf は type-1/raw xrefの
`cache_parsed_object_if_unresolved` と bootstrap resolverの `handle.is_resolved()` gate
でこの順序を保持する。ObjStm member parserの無条件 `updateCache` 相当は別境界として
変更しない（`QPDF.cc:1755-1858`）。self-referential `/Length` fixtureの object value、
warning bytes、linearized outputは `flpdf-64dx9` の focused qpdf differentialで固定する。

2026-09-08（`flpdf-1f9f`）: owner-less bootstrap の ObjStm member parserも
member本体と辞書・配列内の nested direct valueへ同じ description contextを渡すようにした。
qpdf は member の警告を decoded InputSource 名（`<file> object stream N`、
`libqpdf/QPDF.cc:1793-1805`）・parser へ渡す `object M 0`（`:1451-1459`）・parsed offset の
3 つから `QPDFParser::warn` で組み立てる（`libqpdf/QPDFParser.cc:509-513`）。flpdf の
description template はそのレンダリング済み prefix 全体を保持する（`$PO` が offset の
プレースホルダ、`crates/flpdf/src/object_handle.rs:940`）ので、入力 description と
`object stream N` を template に含める — canonical reader の
`object_stream_description_template` と同形。これは
A24の cache/recheck 責務とは独立した description propagation の補正であり、canonical
ResolverHandle側の object-stream routeや reconstruction-only bounded windowは変更しない。
2026-09-08（`flpdf-5snx`）: qpdf の未初期化 handle 契約を
`try_as_dictionary` / `try_as_name` / `try_is_null`へ反映した。
`dereference()` は falseを返し、前二者は `Ok(None)`、後者は `Ok(false)`
となる（`libqpdf/QPDFObjectHandle.cc:2376-2383,265-268,283-286,353-356`）。
値要求経路の `try_dereference` Internal errorと、initialized handleの
resolver error伝播は保持する。A6/A7のconsumer移行とqtest exceptionsは対象外。

2026-09-08（`flpdf-92r5`）: owner-less `BootstrapHandleDocument` に
`DocumentResolver::warn` と `warn_stream_data` を実装し、qpdfの
`QPDF_Stream::warn` → `QPDF::warn`（`libqpdf/QPDF_Stream.cc:695-698`,
`libqpdf/QPDF.cc:487-494`）と同じくwarningを収集してdecodeを継続するようにした。
`ObjectHandle::stream_data_warning`（`crates/flpdf/src/object_handle.rs:6650-6685`）の
parsed offsetあり／なし両方のboundaryを対象にし、ObjStmのrecoverable codec warningで
memberを失わないことをRED/GREENテストで確認した。A24のcanonical cache/recheck
責務、reconstruction-only bounded window、qtest exceptionsは対象外。

2026-09-14（`flpdf-fo71t`）: `Pdf::get_all_objects` は complete raw cache
enumerationへ直接委譲し、raw generationは返却された `ObjectHandle` に保持する。
`canonical_object_refs` / `canonical_live_object_refs` は従来どおり checked
`ObjectRef` projection view として残す。

### A6の追加確認: getParsedOffsetもlazy accessor

`.40` の C8/C25 payload-helper cascade cleanupで、A7の旧
`Pdf::resolve_qpdf_json_handle`（JSON payload helper専用、他callerなし）も撤去した。
一般の `Pdf::resolve` / `resolve_handle` bridge は本記録の対象外であり、別issueの範囲を維持する。

2026-09-06: `QPDFObjectHandle::getParsedOffset` は `dereference()` 後にoffsetを返す
（`libqpdf/QPDFObjectHandle.cc:1875-1882`）。現Rustの
`crates/flpdf/src/object_handle.rs:3671-3673` はslotの素読みであり、
`crates/flpdf/src/job/check.rs:652` は未解決handle取得直後にこれを呼ぶ。
canonical getter契約とcheck consumerを最初のsliceとし、残consumerを順に移行する。
parser内部の呼出（`crates/flpdf/src/parser.rs:428,1758`）はparse中に間接解決を
起こさないqpdf契約も確認する必要があるため、全呼出の機械置換にはしない。
E27の手製source metadata再parseと関連するが、stream data開始offsetとは別の値である。

2026-09-18（`flpdf-4t328`）: pinned qpdf の `getUTF8Value` / `getValueAsUTF8`
はともに裸の `asString()` を通る（`libqpdf/QPDFObjectHandle.cc:680-702`）。
flpdfの `try_get_utf8_value`（warning-producing）と
`try_get_value_as_utf8`（silent）は `ObjectHandle::try_as_string` へ寄せ、
`try_dereference` + 非解決 `as_string` の二重経路を撤去した。
`getStringValue` / `getValueAsString` に対応する raw string accessor は qpdfの
`isString()` 境界が別責務なので変更していない。併せて encryption state の4箇所と
page-label `/P` の1箇所も同じ canonical string routeへ移行した。
これはA6全体をcanonicalへ再分類する変更ではなく、A6の string/UTF-8 cohort内の
mixed callerを削減する bounded cutoverである。

2026-09-08（`flpdf-3yn9.48.28` 実装時点での訂正）: 上記の `check.rs:652` 呼出は
`e91e9913`（`flpdf-3yn9.48.27.2`、typed qpdf warnings/catches移行）で既に撤去
済みであることを確認した — `linearization_parameter_offset` が
`pdf.get_object_handle(candidate).get_parsed_offset()` を呼ぶ経路ごと
`pdf.source_last_offset()` 直接呼出に置き換わっており、`job/check.rs` は
もはや `get_parsed_offset` を一切呼ばない。記録された「check consumerを
最初のslice」という前提は着手時点で無効だった（設計パターン4「記録された
依存順序を疑う」の該当例）。canonical getter契約自体は
`ObjectHandle::try_get_parsed_offset`（`crates/flpdf/src/object_handle.rs`、
`get_parsed_offset` の直後）として実装し、代わりに
`crates/flpdf/src/json/input.rs::JsonReactor::replace_object`
（`QPDF_json.cc:441-445` の `replacement.getParsedOffset()` 呼出に対応、唯一の
非parser内部・非E27対象の生きた consumer）を最初のsliceとして移行した。
qpdf 11.9.0 オラクル確認: 一度も定義されないobject番号を不正値として使うと
offsetなし（`-1`）で一致するが、既出objectを使うケースはqpdf実機で offset
110・flpdf側で offset 126 と乖離することを発見した（`flpdf-0tsv` で追跡、
`set_object_description`/`Json::start()` のcontainer位置トラッキングの
真因調査が必要、本issueのlazy-dereference契約とは無関係な別種の逸脱）。
CLI（`flpdf-cli/src/main.rs:7146`）・qtest metadata
（`flpdf-qtest-tools/src/metadata.rs:261,286`）はE27の対象consumerのため
引き続き未移行（`.25`/`.37`/`.44` が追跡）。

2026-09-08（`flpdf-3yn9.48.31`、Job/CLI JSON section cohort）: qpdfの
`QPDFJob::doJSONPages`/`doJSONEncrypt`（`QPDFJob.cc:1030-1093,1206-1279`）に
対応する `crates/flpdf/src/job/json_sections.rs` の production 区画を
`ObjectHandle` resolving accessorへ切り替えた。`collect_content_refs` と
`image_to_json` は `try_dereference`/`try_as_*` を直接使い、encrypt dictionary
projection は `try_as_dictionary`/`try_as_integer`/`try_as_name` と
`effective_length_bits` の canonical resolverへ委譲する。旧 production 区画を
`rg -n '\.resolve(?:_handle|_handle_ref)?\s*\('` と
`rg -n '\.(as_dictionary|as_array|as_integer|as_name|get_key|has_key|is_null)\s*\('`
（最初の `#[cfg(test)]` 行 1226 より前）で再計測した結果、bridge/accessor
caller はそれぞれ **0 / 0**（変更前は 15 / 16）。streamの辞書viewだけは
qpdfの `getDict`（`QPDFObjectHandle.cc:1257-1262`）に相当する
`try_dereference` 後の `as_stream_dict` として残る。失敗は `Result` のまま
伝播し、qpdfのsection order・helper ownership・JSON出力は変更しない。
残る Job/CLI の他consumer（`job/acroform_field_prune.rs`、`attachments.rs`、
`page_merge.rs`、`rotate.rs`、`page_split.rs`、`json_sections.rs`外のJSON/CLI
caller等）は次の限定sliceで再計測する。

2026-09-14（`flpdf-wkunn`）: `job/json_sections.rs` の pages section は、
qpdf の `QPDFJob::doJSONPages` が使う
`QPDFPageObjectHelper::getPageContents` / `QPDFObjectHandle::getPageContents`
へ接続した。旧 `collect_content_refs` は削除し、返された canonical stream
handle を既存の non-dereferencing JSON serializer へ渡すことで、
`arrayOrStreamToStreamArray` の不正 `/Contents` warning と stream/array/null
正規化を JSON 経路でも共有する。pinned qpdf 11.9.0 の
`chained-indirect-contents.pdf` で warning、stdout、終了コードを比較する
regression test を追加した（`QPDFObjectHandle.cc:1438-1493`、
`QPDFJob.cc:1030-1077`）。

### A6/A7/A8 page-object-helper residual cohort `flpdf-3yn9.48.23.1` (2026-09-08)

The bounded non-qtest `crates/flpdf/src/page_object_helper.rs` cutover now has
zero production occurrences of `.resolve(`, `resolve_handle`,
`resolve_handle_ref`, `get_key`, or `has_key` (measured by a production-only
source contract). Page/Form resource, annotation, rectangle, matrix, and
inherited-attribute reads use the resolving `try_*` accessors; the resolver
error path is covered by `page_helper_propagates_unowned_resolution_errors`.
The remaining direct `as_*` observations in this file are limited to
programmatically parsed inline-image values, newly constructed writer values,
or numeric fallback after the handle has already been resolved; they are not
caller-side resolution bridges. The qpdf order and error boundary remain
anchored to `libqpdf/QPDFObjectHandle.cc:240-446,965-989,2168-2189`.

Before this cohort, the route-caller audit measured global production residuals
of `Pdf::resolve` 219, `Pdf::resolve_handle` 154, and
`Pdf::resolve_handle_ref` 14; after it, 200, 145, and 14 respectively. Panic
`get_key`/`has_key` residuals changed from 92/8 to 88/6. These are global
residuals in later cohorts, qtest-tools, and other page/object files, not a
claim that the parent `.48.23` route is complete. qtest exceptions remain
outside this cohort.

### A6/A7 page-annotation-flatten slice `flpdf-3yn9.48.23.3` (2026-09-09)

The production path in
`crates/flpdf/src/page_annotation_flatten.rs` now has zero explicit
`Pdf::resolve`, `resolve_handle`, or `resolve_handle_ref` bridge callers.
Dictionary, null, integer, and array observations use the resolving
`try_*` accessors. Stream-dictionary inspection retains an explicit
`ObjectHandle::try_dereference` immediately before the non-resolving
`as_stream_dict`, because that is the qpdf `getDict`/stream accessor
boundary and no resolving Rust counterpart exists.

The slice preserves qpdf's
`QPDFPageDocumentHelper.cc:56-138` order: appearance and flag gates precede
resource/XObject mutation, page-content wrappers, and annotation removal.
The production source contract fixes the caller-zero boundary, while
`resolve_array_item_handles_propagates_an_unresolved_child_error` verifies
that a resolver failure remains a `Result`. Test-only legacy flatten modes and
the separate `AnnotationObjectHelper` residual helper boundary remain
outside this slice.

### A6/A7 page-label helper slice `flpdf-3yn9.48.23.4` (2026-09-09)

The production path in
`crates/flpdf/src/page_label_document_helper.rs` now has zero explicit
`Pdf::resolve`, `resolve_handle`, or `resolve_handle_ref` bridge callers.
The live label dictionary, catalog root, effective label, and prefix paths use
`try_dereference`, `try_as_dictionary`, `try_as_name`, `try_as_integer`, and
`try_is_null` at the qpdf accessor boundary. `/P` is the exception: it is
dereferenced through the canonical handle and then read with the silent
`as_string`, falling back to an empty prefix for any other type.
`getLabelForPage` copies `/P` verbatim without inspecting its type
(`QPDFPageLabelDocumentHelper.cc:38,48` — only `/St` gets an `isInteger()`
check at `:41`), so the warning-emitting `try_get_string_value` port must not
read it; doing so raised qpdf's string typeWarning and turned a
non-string-prefix run into exit 3.

The number-tree depth/error policy, raw `/S`/`/P`/`/St` presence, and
`/St` offset reconstruction remain unchanged and are anchored to
`QPDFPageLabelDocumentHelper.cc:1-96,104-133`. The route contract and
`label_range_propagates_an_unresolved_handle_error` cover the caller-zero and
Result-propagation boundaries. The rendering-only qpdf deviation and test-only
fixtures remain outside this slice.

### A6/A7 page-label provenance and foreign-owner follow-up `flpdf-hrgj` (2026-09-10)

The raw label consumer boundary now distinguishes qpdf's primary-owner path
from foreign/destroyed-source paths. Primary raw label copies register every
entry in the persistent foreign-object map as
`WriterObjectOrderKey::primary`, so QDF `%% Original object ID` comments use
the source ObjGen for indirect `/S` and `/P` descendants. Foreign label
dictionaries use `shallow_copy`: direct scalar values become destination-safe
copies while indirect descendants remain foreign and reach the canonical
writer ownership check. This matches qpdf's `handlePageSpecs` primary handle
handoff (`libqpdf/QPDFJob.cc:2511-2593`), split-pages handoff
(`libqpdf/QPDFJob.cc:2960-3010`), `QPDFWriter::enqueueObject`
(`libqpdf/QPDFWriter.cc:1072-1082`), and QDF provenance emission
(`libqpdf/QPDFWriter.cc:1774-1787`).

Pinned qpdf 11.9.0 probes cover valid indirect `/S` and `/P` labels: primary+
secondary `--pages` preserves the qpdf original-object comments; split-pages
and `--empty --pages` return qpdf's foreign/destroyed-QPDF failures instead of
silently copying the handles. The existing raw label dictionary semantics and
the rendering-only deviation remain unchanged.

### A6/A7 page-document final-tree slice `flpdf-3yn9.48.23.5` (2026-09-09)

The final-page clear path in
`crates/flpdf/src/page_document_helper.rs` no longer uses the explicit
`Pdf::resolve` followed by non-resolving `as_dictionary` inspection. The
existing canonical page-tree/root gates remain unchanged; only the
`/Pages` root validation at the final empty-tree mutation now uses
`try_as_dictionary`, preserving lazy resolver errors and the live root
identity.

The qpdf mutation order remains anchored to
`QPDFPageDocumentHelper.cc:37-52` and
`QPDF_pages.cc:253-266,304-316`. The production route contract and
`page_document_helper_qpdf_tests` cover caller-zero, cycle/error context,
and final-page empty-tree behavior. No qtest or qtest-exceptions route is
included.

### A6/A7/A8 outline-helper slice `flpdf-3yn9.48.23.6` (2026-09-09)

The production outline document/object helper cohort now has zero explicit
`Pdf::resolve`, `resolve_handle`, or `resolve_handle_ref` bridge callers
in the migrated accessors. Outline item title/count/destination reads use the
live handle resolver at the qpdf accessor boundary, while raw destination
array page operands remain un-resolved as required by qpdf's
`getDestPage` contract. Catalog/outlines and named-destination traversal
retain the existing live cache and sibling seen-set order.

The source and error boundaries are anchored to
`QPDFOutlineDocumentHelper.cc:16-21,47-90` and
`QPDFOutlineObjectHelper.cc:47-98`. The production route contract and
`resolve_value_handle_propagates_an_unresolved_handle_error` cover
caller-zero and Result propagation. Rendering-only deviations and qtest
exceptions remain outside this slice.

### A6/A7/A8 Job/page/resource/JSON consumer slice `flpdf-3yn9.48.23.8` (2026-09-10)

The remaining non-qtest production consumers in
`job/page_merge.rs`, `job/page_specs.rs`, `job/resource_pruning.rs`, `pages.rs`,
`pages/repair.rs`, `resources.rs`, `overlay_appearance_stream.rs`, and
`document_json.rs` now have zero explicit `Pdf::resolve`, `resolve_handle`, or
`resolve_handle_ref` calls and zero non-resolving `get_key`, `has_key`,
`as_dictionary`, `as_array`, `as_integer`, `as_name`, or `is_null` bridge
callers. The cutover uses the existing `ObjectHandle::try_dereference`,
`try_get_*`, `try_as_*`, and `try_is_*` boundary, preserving `Result` error
propagation and qpdf's accessor order.

The qpdf owner boundaries are `QPDFObjectHandle.cc:240-446,759-785,965-989`
for typed/key accessors and `:2168-2189` for warning/error delivery;
`QPDFPageObjectHelper.cc:224-263,318-399,486-649` for inherited attributes,
XObject traversal, parsing, and resource pruning; `QPDF_pages.cc:39-150` for
page-tree repair/enumeration; `QPDFJob.cc:2251-2632` for shared-resource policy
and page selection; and `QPDFJob.cc:958-1620,3094-3116` plus
`QPDF_json.cc:852-905` for JSON section order and document serialization.

Two silent post-resolution inspections remain intentionally explicit because
there is no resolving `try_as_string`/`try_as_real` counterpart: AcroForm `/T`
name decoding in `job/page_merge.rs` and rectangle real-number fallback in
`pages/repair.rs`. Stream-dictionary views likewise remain after the canonical
resolution step. These are qpdf-shaped direct type observations, not caller-side
resolution bridges. The new `job_page_resource_json_route_contract_tests` fixes
the production caller-zero boundary, and
`inherited_attribute_walk_propagates_an_unresolved_parent_child_error` verifies that a
resolver failure remains a `Result`. qtest and qtest-exceptions consumers remain
outside this slice.

### A6/A7/A8 linearization check/show accessor slice `flpdf-3yn9.48.23.9` (2026-09-10)

The bounded linearization consumer slice in
`crates/flpdf/src/linearization/check.rs` and `show.rs` now uses the resolving
`try_as_integer`, `try_as_array`, `try_as_name`, and `try_is_null` accessors for
qpdf's `/Linearized`, `/L`, `/N`, `/O`, `/P`, `/H`, `/S`, `/T`, and `/PageMode`
observations. The production route contract reports zero non-resolving
dictionary, array, integer, name, null, key, or `Pdf::resolve*` bridge calls in
these two modules. Silent `as_real`/`as_string` observations remain only where
there is no resolving Rust counterpart; qtest exception attribution and writer
emission routes are outside this slice.

The qpdf source boundary is `QPDFObjectHandle.cc:240-446,759-785,965-989,
2168-2189`, with the linearization owner at `QPDF_linearization.cc:84-230,
419-470`. Existing qpdf differential tests for `check-linearization`,
`show-linearization`, page-operation linearization, and deep linearization
remain the behavioral RED/GREEN evidence. The CRLF-normalized
`linearization_accessor_route_contract_tests` guards the production caller-zero
boundary on Windows as well as Unix.

### 2026-09-09 canonical cache cutover supersession

The A1/A2/A9/A10/A11/A13/A15/A16/A17 rows above were authored before
`flpdf-3yn9.48.22` removed the facade cache. Their historical caller counts and
`mixed`/`bridge` descriptions of `ObjectCache`, `CacheEntry`,
`synchronize_cache_with_resolver_xref`, and `compressed_member_parents` are
superseded by the cutover note at lines 144-160. (A24 was removed from this list on
2026-09-19: `flpdf-3yn9.48.173` recounted that row against the post-cutover tree, so it
is no longer a pre-cutover snapshot and the warning must not send readers past it.)
The current production symbols
are the private `Pdf::canonical_object_refs` and
`Pdf::canonical_live_object_refs`; the public qpdf enumeration boundary is
`Pdf::get_all_objects`. The route checker remains structural; this note is the
semantic owner record for the cutover until the next full matrix recount.

### A6/A7 page-splice accessor slice `flpdf-3yn9.48.23.2` (2026-09-09)

The production path in `crates/flpdf/src/page_splice.rs` had 16 explicit
`Pdf::resolve` calls paired with non-resolving dictionary, name, array, or
integer inspection. The bounded slice replaces those pairs with
`try_as_dictionary`, `try_as_name`, `try_as_array`, and
`try_as_integer`; the production source contract now measures zero
`.resolve(`, `resolve_handle`, or `resolve_handle_ref` callers in this
module. Page ordering, direct-leaf promotion, duplicate-page copying,
cycle/count validation, and mutation order are unchanged.

qpdf's `shallowCopy` dereferences before copying
(`QPDFObjectHandle.cc:2073-2079`). flpdf's `shallow_copy` is intentionally
non-resolving, so the duplicate-page copy site in `normalize_insert_pages`
retains the canonical `ObjectHandle::try_dereference` prerequisite rather than
reintroducing `Pdf::resolve`; the copy inside `collect_page_refs` is already
covered by the `try_as_dictionary` that classified the kid. The unresolved-child test
`leaf_count_of_propagates_an_unresolved_child_resolution_error` verifies
fallible resolver propagation, and the route-contract integration test fixes
the caller-zero boundary. The separate default page-tree depth policy remains
outside this accessor slice.

### A6/A7 page-form-xobject accessor slice `flpdf-3yn9.48.181` (2026-09-19)

`crates/flpdf/src/page_form_xobject.rs` already had zero production
`.resolve(`, `resolve_handle`, or `resolve_handle_ref` callers before this
issue; commit `777bc21a8` ("keep production on canonical helper",
2026-08-19) preceded the `.48.23` slice-naming convention and closed the
boundary without a matching route contract or matrix note, which this slice
adds. The production wrapper
`get_form_xobject_for_page` (the sole non-`#[cfg(test)]` function in the
module) makes no A6 non-resolving **type inspection** of its own（**2026-09-19 訂正**:
「accessor calls を一切しない」は言い過ぎだった——`form.object_ref()` を
`page_form_xobject.rs:90` で呼んでいる。ただしこれは helper が返した handle の
identity 取得であって、A6 が対象とする `as_dictionary`/`as_array`/`as_integer`/
`as_name`/`as_string`/`as_real`/`is_null` のような型検査ではない）: it constructs a
`PageObjectHelper` and delegates the whole conversion to its
`get_form_xobject_for_page` method
(`libqpdf/QPDFPageObjectHelper.cc:706-732`, `getFormXObjectForPage`). The
A6/A7 accessor boundary for the box/rotate/user-unit/group/resource reads
that conversion performs is therefore owned by
`crates/flpdf/src/page_object_helper.rs`, closed under the
`flpdf-3yn9.48.23.1` cohort above, not by this file.

The remaining functions in this module (`effective_box_array`,
`leaf_box_array`, `inherited_box_array`, `inherited_rotate_attribute`,
`leaf_user_unit`, `page_group`, and friends) are `#[cfg(test)]`-only
reimplementations kept to assert the canonical helper's output against an
independent walk of the same qpdf fallback chains; they are not part of the
production route. The new
`the_production_wrapper_delegates_without_inspecting_handles` route
contract fixes the caller-zero boundary and asserts the delegation call
itself, so a future change that inlines accessor logic into the wrapper
without going through `PageObjectHelper` fails the contract. `job/overlay.rs`
is the non-test production consumer of both the wrapper function and the
`PageObjectHelper` method directly.

## unknown / probe

本領域は 24 行すべてを source と実行済み probe で分類できたため、`unknown` に落ちた行は無い。
以下は「分類は決まったが、cutover の設計にはさらに観測が要る」項目と、その probe。

1. **A2 / A10 — canonical source-xref key と object cache の実際の乖離量**。両者が食い違う入力が
   どれだけあるかは source からは決まらない。必要 probe:
   `cargo test -p flpdf --features qpdf-zlib-compat` を通した状態で、
   `Pdf::get_all_objects()` と canonical live view の結果差分を fixture 全体
   （`crates/flpdf/tests/fixtures/`）で取る一時ハーネスを書き、差分が出る fixture を列挙する。
   差分があるfixtureはcanonical cutoverのRED候補になる。差分ゼロでも責務同一性や
   全caller移行の証明にはならず、一括削除の根拠にはしない。writer等のconsumerを
   責務ごとに移行し、最後にcaller-zeroを確認してcacheを削除する。
2. **A12 — `.48.20`で観測差を解消**。public factoryのコンテナcloneで
   retained aliasのmutationが出力に届かないREDを確認し、canonical promotionへ移した。
   `tests/oracle/qpdf_make_indirect_object_probe.cc`と
   `qpdf_make_indirect_object_states_probe.cc`はqpdf 11.9.0で再昇格、共有値のobjgen、
   reserved/destroyed、未解決入力、最大IDの契約を確認する。
3. **A13 — canonical removalとtest facadeを区別する**。qpdfのcache erase / og解除
   （`libqpdf/QPDF.cc:1995-2005`）を担うprimitiveは現Rustにもある。旧記述の
   「flpdfはhandle identityを残す」は撤去済みvariantと混同していた。
   今後の検証対象はtest facadeのcache同期・mutation bookkeepingを外した後も、
   floating nullとcache/xref removalのcanonical契約が保たれること。privateで正当な
   qpdf primitiveとそのtestを、production callerが0であることだけで削除しない。
   **2026-09-19 追記（`flpdf-3yn9.48.205`）で解消**: `default_xref_entries`
   除去が「未文書化の第2 map」かという問いは、qpdfの単一`m->xref_table`を
   flpdfが2つの互いに排他な集合へ分割した結果であり忠実な翻訳と判明、撤去も
   markerも不要と確定した。`default_xref_warnings`/`allocated_object_refs`の
   除去（qpdf対応物なし）には`// qpdf-deviation` markerを追加し、
   `default_xref_warnings`の除去漏れ（`discard_cached_generations`との非対称）は
   RED→GREENで修正済み。本行に残るtest facade二重entry自体は未解消。
4. **A20 / A1(3) — bootstrap 期の handle が canonical cache に持ち越されるか**。
   `BootstrapCache::drop` は自分の `handles` を disconnect するが、bootstrap で作られた
   `ObjectHandle` が後で `ResolverCore::object_cache` にも入るなら、同じ handle が 2 回
   disconnect され（2 回目は `crates/flpdf/src/object_handle.rs:2540-2542` の早期 return）、
   逆に bootstrap 側だけが持つ handle は canonical の teardown walk から漏れる。
   必要 probe: `BootstrapCache::drop` の直前・直後で
   `ResolverHandle::registered_handle(ref).is_same_object_as(bootstrap_handle)` を
   全 fixture について評価する一時テストを書き、重なりの有無を確定する。
   併せて `crates/flpdf/src/reader.rs:1329` の `Pdf::resolver_is_uniquely_owned`
   （現状 `#[cfg(test)]`）が drop 直前に全 fixture で `true` を返すことも確認する
   （`ResolverHandle` を外部で `Rc` 保持する経路が生じると A20 の「窓は生じない」論拠が崩れるため）。


### 2026-09-10 current caller audit: outline/destination remap bounded cutover

`flpdf-3yn9.48.23.13` migrated the non-qtest production callers in
`crates/flpdf/src/job/outline_dest_remap.rs`. Before the cutover the fresh
tracker measured 2 `Pdf::resolve` callers in that file; after the cutover the
scoped production counts are zero for `resolve`, `resolve_handle`, and
`resolve_handle_ref`, while the existing `try_*` destination/accessor routes
remain in place. The route contract is
`crates/flpdf/tests/outline_dest_remap_route_contract_tests.rs`.

The qpdf source boundary is `libqpdf/QPDFJob.cc:2469-2470,2585-2608`:
original page-tree membership drives null-out, and surviving destination
references are remapped without dropping navigation entries. The handle-level
authority is `libqpdf/QPDFObjectHandle.cc:240-446,965-989,2168-2189`. The
remaining qtest exception and unrelated struct-tree/thread-bead, writer/CLI,
and stream caller counts are intentionally not included in this bounded slice.
### 2026-09-10 current caller audit: thread-bead bounded cutover

`flpdf-3yn9.48.23.14` migrated the non-qtest production callers in
`crates/flpdf/src/thread_bead_p.rs`: the fresh pre-cutover census was
`resolve_handle_ref: 6` and `Pdf::resolve: 2`. The post-cutover scoped counts
are zero, and the now-unused `Pdf::resolve_handle_ref` facade was removed from
`crates/flpdf/src/reader.rs`. The route contract is
`crates/flpdf/tests/thread_bead_route_contract_tests.rs`.

The qpdf boundary is `libqpdf/QPDFJob.cc:2469-2470,2599-2608` for page-driven
null-out and `libqpdf/QPDFWriter.cc:1110-1160` for dictionary null visibility;
the handle-level resolution/error behavior is
`libqpdf/QPDFObjectHandle.cc:2375-2383,240-446,965-989,2168-2189`. The
remaining qtest exception and unrelated struct-tree, writer/CLI, and stream
caller counts are intentionally not included in this bounded slice.

### 2026-09-10 current caller audit: page-extract bounded cutover

`flpdf-3yn9.48.23.15` migrated the two non-qtest production callers in
`crates/flpdf/src/page_extract.rs`: the fresh pre-cutover census was
`Pdf::resolve: 2`, at the copied-page `/Parent` mutation and duplicate-page
shallow-clone sites. The post-cutover scoped count is zero. The route contract
is `crates/flpdf/tests/page_extract_route_contract_tests.rs`.

The qpdf boundary is `libqpdf/QPDF_pages.cc:205-250`, where duplicate pages
are shallow-copied and `/Parent` is replaced, with receiver-resolution
contracts in `libqpdf/QPDFObjectHandle.cc:1200-1208,2073-2079` and the
`QPDFPageDocumentHelper::addPage` delegation in
`libqpdf/QPDFPageDocumentHelper.cc:36-53`. flpdf's `replace_key` already
resolves its receiver; `shallow_copy` intentionally does not, so the latter
retains an explicit canonical `try_dereference` at qpdf's boundary. Page
selection, duplicate identity, shared children, PageLabels, and writer
provenance remain outside the accessor-only change. qtest exceptions, the
thread-bead/struct-tree drop-family, and the separate merge/drop semantic
issue remain out of scope.

### 2026-09-10 current caller audit: AcroForm appearance renderer bounded cutover

`flpdf-3yn9.48.23.16` migrated the four non-qtest production
`Pdf::resolve` callers in
`crates/flpdf/src/form_field_object_helper/rendering.rs`: the
`resolve_canonical` helper and the widget boundaries in appearance
installation, Tx generation, and Ch generation. The post-cutover scoped
production count is zero. The route contract is
`crates/flpdf/tests/form_field_rendering_route_contract_tests.rs`.

The qpdf boundary is `libqpdf/QPDFFormFieldObjectHelper.cc:766-852` for
appearance selection, rectangle/font lookup, and `ValueSetter` installation;
`libqpdf/QPDFAcroFormDocumentHelper.cc:393-415` owns Tx/Ch dispatch; and
`libqpdf/QPDFObjectHandle.cc:240-446,789-824,965-989` owns resolving typed/key
access. flpdf now uses canonical `try_dereference`/`try_*` accessors at each
equivalent graph boundary. Silent stream-dictionary and parser-token/string-
real observations remain only after dereference where no equivalent silent
resolving accessor exists. Existing rendering layout and malformed-input
warning behavior are covered by the focused FormField and CLI qpdf tests;
qtest exceptions and unrelated AcroForm/FileSpec/signature routes remain out
of scope.
### 2026-09-10 current caller audit: FormField field-tree bounded cutover

`flpdf-3yn9.48.23.17` migrated the non-qtest production resolver/accessor
sites in `crates/flpdf/src/form_field_object_helper.rs`. The fresh census had
four explicit `Pdf::resolve` sites (the shared `resolved` helper plus
`clear_need_appearances_after_generation`) and residual non-resolving
key/dictionary/array/name/integer/null observations. The post-cutover
production route has zero `Pdf::resolve`, `resolve_handle`,
`resolve_handle_ref`, and legacy `resolved` callers. The route contract is
`crates/flpdf/tests/form_field_route_contract_tests.rs`.

The qpdf boundary is `libqpdf/QPDFFormFieldObjectHelper.cc:30-236` for
parent-chain, inherited values, names, values, and flags,
`libqpdf/QPDFFormFieldObjectHelper.cc:267-285` for choices, and
`libqpdf/QPDFFormFieldObjectHelper.cc:300-469` for button/value mutation;
`libqpdf/QPDFObjectHandle.cc:240-446,965-989,2168-2189` for resolving typed and
key access; and `libqpdf/QPDFAcroFormDocumentHelper.cc:365-415` for
`NeedAppearances`. Direct-parent cycle guards and qpdf mutation order remain
in place. String/boolean observations without a silent resolving `try_as_*`
counterpart are performed only after `try_dereference`, rather than using a
warning-producing fallback. qtest exceptions and unrelated rendering,
writer/CLI, and stream routes remain outside this bounded slice.

### A6/A7/A8 writer rewrite-renumber accessor slice `flpdf-3yn9.48.23.18` (2026-09-10)

The production `writer/rewrite_renumber.rs` walk now follows qpdf's writer
queue boundary. `QPDFWriter::enqueueObject` keeps indirect identity separate
from direct recursive array/dictionary traversal, and `writeStandard` consumes
the resulting breadth-first queue (`libqpdf/QPDFWriter.cc:1072-1141,2907-3044`).
`writeObjectStream` preserves its source/member two-pass behavior and
`/Extends` handling (`libqpdf/QPDFWriter.cc:1606-1758`). Every qpdf typed/null
observation dereferences at entry (`libqpdf/QPDFObjectHandle.cc:240-446,
857-866,965-1015`); `isIndirect` remains an identity predicate that does not
resolve (`include/qpdf/QPDFObjectHandle.hh:353,1630-1641`).

The fresh scoped census had seven `Pdf::resolve` sites and three
non-resolving `is_null` sites. The post-cutover production census is zero for
those bridges and for the removable non-resolving dictionary/array/integer/name
and key accessors. `try_as_array`, `try_as_dictionary`, and `try_is_null` now
own the corresponding boundaries; `as_stream_dict` is retained only after a
canonical dereference supplied by those accessors. Catalog-first BFS,
array-versus-dictionary null visibility, stream `/Length`/parameter exclusions,
removed-reference filtering, source-backed object-stream membership and
`/Extends`, and depth/error propagation are unchanged. The production route
contract is extended in `crates/flpdf/tests/rewrite_renumber_module_route_tests.rs`,
and `canonical_children_propagate_resolution_errors` verifies fallible child
resolution. qtest and qtest-exceptions routes, active `.48.7/.48.10/.48.49`
sessions, and shared writer emission ownership remain outside this slice.
### A6/A7/A8 linearization plan accessor slice `flpdf-3yn9.48.23.19` (2026-09-10)

The production linearization planning walk now follows qpdf's canonical handle
resolution at every remaining page/resource closure, inherited-parent,
reachable-object, root/page, and outline boundary. `QPDF::optimize` owns the
ordered live page and inherited-attribute traversal
(`libqpdf/QPDF_optimization.cc:57-118`), while
`QPDF::calculateLinearizationData` owns object-user categorization
(`libqpdf/QPDF_linearization.cc:963-1140`) and the subsequent part ordering
(`libqpdf/QPDF_linearization.cc:1147-1265`). qpdf typed/key/null
accessors dereference at entry (`libqpdf/QPDFObjectHandle.cc:240-446,965-1015,
2375-2383`), and `writeLinearized` does not perform an extra cache warmup
before optimization (`libqpdf/QPDFWriter.cc:2536-2554`).

The fresh scoped census had seven `Pdf::resolve` sites in
`linearization/plan.rs`; the post-cutover production route has zero explicit
`Pdf::resolve`, `resolve_handle`, or `resolve_handle_ref` calls and no removable
non-resolving accessor bridge. Existing `try_is_dictionary_of_type`,
`try_as_dictionary`, `try_get_key`, `try_has_key`, and `try_is_stream_of_type`
now own the equivalent boundaries. Resource-first DFS, `/Parent` ancestry,
page-tree boundary exclusion, resurrectable-null edge context, object-stream
reachability, outline routing, ordering, and Result/error propagation are
unchanged. The route contract is extended in
`crates/flpdf/tests/linearization_accessor_route_contract_tests.rs`, and
`page_tree_classification_propagates_resolution_errors` covers a fallible
classification boundary. qtest and qtest-exceptions routes, active
`.48.7/.48.10/.48.49` sessions, linearization emission, and separate Part 2/3
semantic issues remain outside this slice.

### A6/A7/A8 linearization writer accessor slice `flpdf-3yn9.48.23.20` (2026-09-10)

The production target functions in `linearization/writer.rs` now follow qpdf's
writer-owned handle boundary. `QPDFWriter::writeObjectStream` detects stream
members and emits the two-pass ObjStm through `writeObject`/
`unparseObject` (`libqpdf/QPDFWriter.cc:1606-1810`), whose ObjectHandle
operations resolve before type/key/unparse observation
(`libqpdf/QPDFObjectHandle.cc:240-446,965-1015,1257-1262,1575-1593`). The
linearized path reaches this work after the common setup order
(`libqpdf/QPDFWriter.cc:2536-2561`).

The fresh scoped census had four `Pdf::resolve` sites and five panic
`get_key` sites. The post-cutover target-function route has zero removable
`Pdf::resolve`, `resolve_handle`, `resolve_handle_ref`, `get_key`, `has_key`,
or non-resolving type accessor calls. ObjStm stream classification resolves
with `try_dereference` before `as_stream_dict`, body/outline/Catalog reads use
canonical `try_*` or writer serialization, and Type/Length/Filter/N/First
emission order is preserved. Source/member order, `/Extends`,
encryption/newline, outline hint ownership, ADBE status, identity, and Result
propagation remain unchanged. The route contract targets only these functions
and guards stream-observation order; `body_object_append_propagates_member_resolution_errors`
covers fallible emission. qtest and qtest-exceptions routes, active
`.48.7/.48.10/.48.49` sessions, plan/check/show, shared emission redesign, and
unrelated hint/Part 2/3 semantics remain outside this slice.
### A6/A7/A8 standard writer accessor slice `flpdf-3yn9.48.23.21` (2026-09-10)

The remaining standard-writer observations in `crates/flpdf/src/writer.rs` now
follow qpdf's live writer-handle boundary. `QPDFWriter::writeObjectStream` and
`writeObject` resolve source handles while writing ordinary objects and ObjStm
members (`libqpdf/QPDFWriter.cc:1606-1810`); special-stream setup and the PCLm
queue use the same writer-owned observation boundary
(`libqpdf/QPDFWriter.cc:1914-1931,2928-2954`). Typed, key, stream, and null
accessors resolve their receiver at entry
(`libqpdf/QPDFObjectHandle.cc:240-446,965-1015,1257-1262,1575-1593`).

The fresh scoped census found seven explicit `Pdf::resolve` sites and one
non-resolving `/Root` `is_null` site in the standard writer. After the cutover,
PCLm source handling, specialized-root validation, QDF pre-scan and body
emission, source-backed `/Extends`, and page-content container discovery use
`try_dereference`, `try_get_key`, `try_is_null`, or the canonical typed
accessors; the scoped production route has zero explicit `Pdf::resolve`,
`resolve_handle`, `resolve_handle_ref`, `get_key`, `has_key`, and `is_null`
bridges. `as_stream_dict` is retained only after canonical dereference.
Generated direct-ID helper `as_array`/`as_string` observations are deliberately
not part of this row. Object-stream member serialization remains owned by the
writer's canonical serializer, while numbering, marker placement, content
normalization, output ordering, and error propagation are unchanged. The route
contract is `crates/flpdf/tests/writer_accessor_route_contract_tests.rs`.
qtest and qtest-exceptions routes, active `.48.7/.48.10/.48.49` sessions,
shared live queue/emission redesign, and generated direct-ID helper migration
remain outside this bounded slice.
This is the `writer.rs` coordinator slice only: `writer/pclm.rs::Plan::build`
still has its separate mixed-route `is_null`/`Pdf::resolve` observations at
`pclm.rs:40,57,63,87`, so the complete PCLm planner route is intentionally not
closed here. The existing PCLm route classification remains mixed until that
separate helper slice is completed.

### 2026-09-10 current caller audit: optimization bounded cutover

`flpdf-3yn9.48.23.11` migrated the non-qtest production callers in
`crates/flpdf/src/optimization.rs` and
`crates/flpdf/src/optimization/inherited_attrs.rs`. Before the cutover the
fresh tracker measured `optimization.rs` `Pdf::resolve: 2` and
`optimization/inherited_attrs.rs` `Pdf::resolve: 3`, `resolve_handle: 2`,
`get_key: 3`, and `has_key: 1`; after the cutover each of those scoped
production counts is zero. The route contract is
`crates/flpdf/tests/optimization_accessor_route_contract_tests.rs`.

The qpdf source boundary is `libqpdf/QPDF_optimization.cc:70-78,117-187,190-245`:
qpdf resolves the live root before its `/Outlines` test, enumerates the four
inheritable keys in the page walk, resolves each value for the null-as-absent
decision, and uses the same ordered walk for direct and indirect descendants.
The handle-level authority is
`libqpdf/QPDFObjectHandle.cc:240-446,965-989,2168-2189`; flpdf now reaches it
through `try_dereference`, `try_get_key`, `try_has_key`,
`try_as_dictionary`, `try_as_array`, and `try_is_dictionary_of_type` rather
than through a caller-side `Pdf::resolve` or panic accessor. The remaining
qtest exception and unrelated writer/CLI/stream caller counts are intentionally
not included in this bounded slice.
### 2026-09-10 current caller audit: AcroForm field-prune bounded cutover

`flpdf-3yn9.48.23.12` migrated the non-qtest production callers in
`crates/flpdf/src/job/acroform_field_prune.rs`. Before the cutover the fresh
tracker measured 12 `Pdf::resolve` callers in that file; after the cutover the
scoped production counts are zero for `resolve`, `resolve_handle`,
`resolve_handle_ref`, non-resolving `as_dictionary`/`as_array`/`as_name`/
`is_null`, and panic `get_key`/`has_key`. The route contract is
`crates/flpdf/tests/acroform_field_prune_route_contract_tests.rs`.

The qpdf source boundary is `libqpdf/QPDFJob.cc:2585-2645` and
`libqpdf/QPDFAcroFormDocumentHelper.cc:235-365`: page selection snapshots
original page membership, retains fields associated with selected widgets, and
resolves field-tree children through qpdf's handle accessors. The common lazy
and warning/error boundary is
`libqpdf/QPDFObjectHandle.cc:240-446,965-989,2168-2189`. The remaining qtest
exception and unrelated writer/CLI/stream caller counts are intentionally not
included in this bounded slice.

## 2026-09-06 再監査の issue 対応

親 epic は `flpdf-3yn9.48`。下表は責務と実装 issue の対応であり、完了状態は `bd show <id>` で確認する。
各 issue の受入条件に qpdf 根拠、最初の consumer、残 caller と削除条件を記録した。

| 対象行 | Beads issue | 責務 / 移行 slice |
|---|---|---|
| `A1` / `A9` / `A20` | `flpdf-3yn9.48.12` | QPDF document stateをparse前から所有しclassic trailerを同じcacheへ生成する |
| `A1` / `A20` | `flpdf-3yn9.48.15`（child `.48.72` / `.48.73`） | owner-less public xref API/production bootstrap routeを`.48.72`、canonical warning live sinkとreplay/deferral撤去を`.48.73`で実施する |
| `A11` / `A12` | `flpdf-3yn9.48.20` | makeIndirectObjectのclone allocatorをcanonical identity promotionへ移行する |
| `A9` / `A13` / `A16` / `A17` | `flpdf-3yn9.48.21` | 書込み元が消えたqpdf_removed_refs空集合フィルタを撤去する |
| `A1` / `A2` / `A9` / `A10` / `A11` / `A13` / `A15` / `A16` / `A17` / `A24` | `flpdf-3yn9.48.22` | 最後のconsumer移行後にfacade ObjectCache・同期・provenanceを撤去する |
| `A6` / `A7` / `A8` | `flpdf-3yn9.48.23` | accessor移行後にpublic resolve・panic convenience bridgeを撤去する |
| `A18` | `flpdf-3yn9.48.24` | writer共有cache観測への移行後にdirty trackingを撤去する |
| `A22` | `flpdf-3yn9.48.25` | test0 cutover後にsource metadata再parse・window・64回retry budgetを撤去する |
| `A6` / `A22` | `flpdf-3yn9.48.28` | getParsedOffsetをlazy dereference契約へ揃えcheck consumerを移行する |
| `A6` / `A7` / `A8` | `flpdf-3yn9.48.29` | ObjectHandle resolving accessorへreader/resolver consumerを移行する |
| `A6` / `A7` / `A8` | `flpdf-3yn9.48.30` | ObjectHandle resolving accessorへpage/object helper consumerを移行する |
| `A6` / `A7` / `A8` | `flpdf-3yn9.48.31` | ObjectHandle resolving accessorへJob/CLI consumerを移行する |
| `A6` / `A7` / `A8` | `flpdf-3yn9.48.32` | ObjectHandle resolving accessorへwriter/linearization consumerを移行する |
| `A6` / `A7` / `A8` | `flpdf-3yn9.48.33` | ObjectHandle resolving accessorへqtest tools consumerを移行する |
| `A23` | `flpdf-3yn9.48.34` | legacy_dictionary_keyのparser warning consumerをcanonical nameへ移行する |
| `A23` | `flpdf-3yn9.48.35` | legacy_dictionary_keyのwriter name emission consumerをcanonical nameへ移行する |
| `A23` | `flpdf-3yn9.48.36` | legacy_dictionary_keyのstream-filter key判定 consumerをcanonical nameへ移行する |
| `A22` | `flpdf-3yn9.48.44` | qtest test0/1をcanonical pipe/loggerへ移し手製stream診断を撤去する |
| `A9` / `A11` | `flpdf-3sbf` | ObjGen object 0 の不変条件 |

### Raw `QpdfObjGen` consumer boundary — `flpdf-r3vn` (2026-09-11)

The `.48.78` primitive is now consumed outside the resolver cache. The
remaining ObjectHandle, stream, encryption, writer, xref, JSON, and CLI
surfaces must use the raw `QpdfObjGen` identity before attempting the valid
`ObjectRef` projection. qpdf's source boundaries are
`libqpdf/QPDF.cc:120-180,1330-1345,1540-1755`,
`libqpdf/QPDF_encryption.cc:325-357,954-968`, and
`libqpdf/QPDFObjectHandle.cc:1574-1593`. The qpdf parser's generation limit
belongs only to `N G R` parsing (`libqpdf/QPDFParser.cc:157-178`); it does not
apply to object headers, encryption keys, stream providers, cache keys, or
unparse identity.

### A6/A7/A8 final facade cleanup `flpdf-3yn9.48.23.10` (2026-09-12)

The final non-qtest cleanup removes the caller-side resolution and panic-key
facades from the normal flpdf build. All core source, unit-test, integration-
test, CLI-test, and example callers now use the existing fallible
`ObjectHandle::try_*` accessors. The only production changes outside tests are
`DictItemCursor::current`, which now fetches its live child through
`try_get_key` while retaining its value-returning cursor contract, and the
resource merge path, which propagates `try_has_key` errors.

The qpdf authority is unchanged: typed/null accessors dereference at entry
(`libqpdf/QPDFObjectHandle.cc:240-446`), dictionary key access uses the same
boundary (`libqpdf/QPDFObjectHandle.cc:965-1015`), and warning/error delivery
is owned by the handle/document boundary (`libqpdf/QPDFObjectHandle.cc:2168-2189`).
Explicit `QPDF::resolve` remains private to `QPDFObject` through
`QPDF::Resolver` (`include/qpdf/QPDF.hh:770-781,1031`; implementation
`libqpdf/QPDF.cc:1699-1753`), so `ObjectHandle::try_dereference` and the
fallible `try_*` accessors are the canonical flpdf routes.

The post-cleanup caller census on this worktree, based on `origin/main`
`2928b4ef2`, found zero non-qtest
production and test callers for `Pdf::resolve`, `Pdf::resolve_handle`,
`resolve_handle_ref`, `resolve_qpdf_json_handle`, `ObjectHandle::get_key`, and
`ObjectHandle::has_key`. `Pdf::resolve` and the two panic key methods remain
only behind the hidden `qtest-driver` feature so the separate qtest-exception
session can preserve its existing boundary; those callers are an explicitly
excluded denominator, not normal library routes. The route contract is
`crates/flpdf/tests/final_accessor_route_tests.rs`.

### A6 name/number-tree accessor slice `flpdf-3yn9.48.208.7` (2026-10-01)

`nntree.rs` now keeps the qpdf key-validity and iterator-value boundaries
separate. `TreeKey::is_valid_key` uses resolving `try_is_string`/
`try_is_integer`, while `value_from_handle` uses qpdf-shaped
`try_get_utf8_value`/`try_get_int_value`; `resolved_key` composes those
operations. `update_current` uses the value accessor for every in-range
iterator slot, matching qpdf `updateIValue`
(`QPDFNameTreeObjectHelper.cc:88-98`,
`QPDFNumberTreeObjectHelper.cc:90-100`). `increment` checks key validity after
crossing into a `/Kids` leaf and skips malformed keys with qpdf's warning, as
`NNTreeIterator::increment` does after `deepen` (`NNTree.cc:114-151`). The
internal `find` lower-bound check keeps the raw cursor position and validates
the key before comparison; malformed keys therefore reach binary search
without conversion to a default iterator value (`NNTree.cc:840-852,781-792`).
Repair traverses the raw iterator and inserts its raw handles, and removal
advances a raw position before `increment` when deleting the last item or leaf
(`NNTree.cc:807-816,903-919,440-445,483-489`). The Rust repair and removal
paths keep that position unmaterialized until a typed cursor value is needed.
Keyed removal returns directly from the raw `NNTreeImpl::remove`, while the
public cursor helper calls `updateIValue` after removal
(`NNTree.cc:942-953`, `QPDFNameTreeObjectHelper.cc:127-132`,
`QPDFNumberTreeObjectHelper.cc:129-134`). The Rust keyed path therefore leaves
the successor raw, and `NameTreeCursor::remove`/`NumberTreeCursor::remove`
materialize it only after raw mutation completes. Raw removal still checks that
the successor has both key and value slots (`NNTree.cc:53-60,446-450`). The
optional `LiveDictionary` lookup uses `try_is_null` on the returned child
handle.

The RED/GREEN route contract covers all three former non-resolving production
calls. Behavior tests cover indirect string/integer keys, qpdf's empty-string
and zero defaults on wrong-typed iterator keys, malformed-key skip and warning
order both within a leaf and across leaves, structural find errors, automatic
repair warning order, keyed and cursor removal around malformed successors,
short-pair errors after removal, deletion after malformed neighboring keys,
and indirect-null `/Kids`. `find`
tests assert that internal search emits no iterator-value type warnings.
Pinned qpdf 11.9.0 C++ probes confirm that both tree helpers skip malformed
keys across `next` and `previous` leaf transitions with one tree warning, that
auto-repair leaves a wrong-first-key tree with its structural error and one
repair warning, and that deleting the last leaf does not read a malformed key
in the previous leaf. Keyed removal succeeds without a type warning for a
malformed successor, while cursor removal exposes qpdf's direct typeWarning
exception or indirect default value plus warning. The probes also confirm that
a NumberTree search below an invalid first key raises the structural tree error
and that a NameTree query can bypass an invalid first key when binary search
reaches a later matching key. Appending an uninitialized handle to a qpdf array
throws before an NNTree exists, so it is excluded as an NNTree input. Focused
name/number-tree, logger-failure, page-label, and embedded-files tests pass.

The post-cutover `qpdf-route-callers.py` inventory in this worktree based on
main `810bd8d7` is 234 production calls across the nine symbols, down from
237: `as_integer` 18,
`as_string` 36, and `is_null` 73; the other six counts are unchanged. This is a
syntactic inventory and still includes non-resolving accessor implementations
inside `object_handle.rs`. A6 remains `mixed`; the remaining production caller
families require their own source and call-chain audits.

### A6 hybrid-xref key-presence slice `flpdf-3yn9.48.208.29` (2026-10-03)

`xref.rs::merge_xref_stream_from_classic_trailer_with_build_diagnostics` now
checks `/XRefStm` with `loaded.loaded.trailer.try_has_key` before the existing
ignore-xref-streams gate. qpdf 11.9.0's `QPDFObjectHandle::hasKey` resolves the
trailer handle and treats both direct-null and indirect-null values as absent
(`QPDFObjectHandle.cc:965-975`; `QPDF_Dictionary.cc:97-101`). The source-route
guard pins the resolving accessor and key-check ordering. qpdf differential
tests compare `--show-npages` for both null forms; each side exits 0, prints
`1`, and emits no stderr. The post-cutover syntactic inventory is 149
production calls: `as_dictionary` 14, `as_array` 13, `as_integer` 9,
`as_name` 16, `as_string` 28, `as_real` 13, `is_null` 56, `get_key` 0, and
`has_key` 0. This is one caller migration; A6 remains mixed while other
production callers remain.

### 分類集計

<!-- route-matrix-aggregate: document-tally unit=area-physical file=a-objecthandle-resolver.md -->

| 分類 | 件数 | 行 |
|---|---|---|
| canonical | 20 | A1, A2, A3, A4, A5, A7, A8, A9, A10, A11, A12, A14, A15, A18, A19, A20, A21, A22, A23, A24 |
| mixed | 4 | A6, A13, A16, A17 |
| bridge | 0 | — |
| unknown | 0 | — |
