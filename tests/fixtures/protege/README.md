# `tests/fixtures/protege/` —— Protégé 亲手写的样本（AC-29b 取材表）

> 本文件是 **取材表 + 实测记录**，不是判据。判据在 `04 AC-29b`、`02 §19.3.0` / `§19.3.1`。
> 6 个样本**全部手写**，一个字节都不是 `onto owl export` 的产物 —— 自产自测只能证明自洽，
> 不能证明兼容（@lead 在 #382 已实测出「我们导出的文件我们能读」而 Protégé 写的一个都读不了）。

## 0. 一句话结论（先读这段，否则会误读下表）

**L0 可读：4/6**（base `9be0328`，release；每次结论都是当场复跑，见 §4）。四个样本（`basic.*` 三份
同一模型的三种语法 + `annotations.owl`）今天**能读入**；`collections.owl` 与 `advanced.owl` 今天**读不动**，
但**不是崩溃、不是静默丢** —— 各报 `ONTO-REF-001` 并点名缺哪种结构（R3 的正确行为）。
两条红的根因是**同一件事**：`owl:oneOf` 在**类位置**（`ObjectOneOf`）不在 `02 §19.2` 的 16 个类表达式
变体内；`advanced.owl` 另外还挡着 5 个公理变体（§2.4）。这些都要改 `crates/onto-owl/src/model.rs`
（brief #397 / @owl-model），**不在本 OWN**。

> 与上一版（base `7d19c78`）的差异，如实写下来：`annotations.owl` 从 **FAIL → PASS**（#383 落了根元素
> `xml:base` 与隐式 `Declaration`），`collections.owl` 的 `rdf:parseType="Collection"` 已能读，
> 只剩类位置的 `oneOf` 一条红。判据一个字没改，是产品变了。

| 样本 | 语法 | 行数 | L0 可读 | L1 往返保真 | L2 结构等价 | L3/L4 |
|---|---|---|---|---|---|---|
| `basic.owl` | RDF/XML | 48 | **PASS** exit=0，28 公理 | **PASS** | **PASS** | **不承诺** |
| `basic.ttl` | Turtle | 45 | **PASS** exit=0，28 公理 | **PASS** | **PASS** | **不承诺** |
| `basic.ofn` | Functional | 44 | **PASS** exit=0，28 公理 | **PASS** | **PASS** | **不承诺** |
| `annotations.owl` | RDF/XML | 38 | **PASS** exit=0，18 公理（`imports=1`） | **PASS**（读→写→再读 `owl diff --summary` ⇒ `empty: true`，公理/IRI 集合一致） | **PASS**（导出 functional 得 8 条 `Declaration`：Class 4 / ObjectProperty 2 / DatatypeProperty 1 / NamedIndividual 1）;但「产物与原文件 rdflib **图同构**」判不了，见 §5 第 7 条 D-6 | **不承诺** |
| `collections.owl` | RDF/XML | 93 | **FAIL（明确点名）** `ONTO-REF-001`：类位置的 `owl:oneOf`（`ObjectOneOf`） | **NOT-RUN** | **NOT-RUN** | **不承诺** |
| `advanced.owl` | RDF/XML | 127 | **FAIL（明确点名 6/8）** `ONTO-REF-001` ×18：`oneOf` / `hasKey` / `NegativePropertyAssertion`×2 / `AllDisjointProperties` / `rdfs:Datatype`+`xsd:minInclusive` —— **`hasSelf` 与 `equivalentProperty` 没被点名，是缺陷 D-4/D-5**（§3） | **NOT-RUN** | **NOT-RUN** | **不承诺** |

三态按 `04 §5`：**PASS / FAIL / NOT-RUN**。上游没产出（L0 红）⇒ 下游记 **NOT-RUN**，不记 FAIL
（「没测到」≠「测了不对」）。**L3 语义（推理）/ L4 GUI 明确不承诺**——`02 §19.3.0` 的五级里这两级
不在「兼容」的词义内（NG-01、NG-04），本目录也不提供它们的任何证据。

## 1. AC-29b → 文件（逐条）

判据原文见 `04` 的 AC-29b 行；基准是 `02 §19.3.0` 的五级。

| AC-29b 条款 | 由谁提供 | 实测（本机 base `9be0328`，release 构建） |
|---|---|---|
| (1) 必须能读入（或**明确报 NOT-RUN 并写明缺哪种结构**，不许崩溃） | 6 个样本 | 4 个 exit=0；2 个 exit=1 且 message 点名缺的结构（`collections.owl` 点名 `ObjectOneOf`；`advanced.owl` 点名 6/8，**2 个没点名 = D-4/D-5**）；**无 panic、无栈回溯** |
| (2) 隐式出现的 IRI 必须自动补 `Declaration` | `annotations.owl`（`hasPart`/`Impeller` 只在 restriction 里出现）+ `collections.owl`（`hasDevice`/`hasPart` 有声明，`Impeller` 只在 restriction 里） | **PASS（D-3 已修）**：`annotations.owl` 导出 functional 得 8 条 `Declaration`，`Impeller`（Class）与 `hasPart`（ObjectProperty）都在，再导入不再报「被引用但未声明」 |
| (3) 往返后公理集合与 IRI 集合一致 | `basic.*` 三份（同一模型三种语法） | **PASS**：`total_changes=0`、`n_iris=24` 三份完全相同、图同构 |
| (4) 禁止只测自己导出的文件 | 本目录全部 | 6/6 手写；**没有一份**是 `onto export` 产物（§4 给了自证命令） |
| 第三方工具读通 | `basic.owl` / `basic.ttl`（rdflib 7.6） | **PASS**：两份各 **30 三元组、零警告**，且 `rdflib.compare.isomorphic == True`。`basic.ofn` 的第三方判定器**不存在**（05 Q-20：OWL API 缺 `hppcrt`）⇒ 只声称「自洽」，见 §2 |

## 2. 六个样本各是什么（以及为什么长这样）

### 2.1 `basic.owl` / `basic.ttl` / `basic.ofn` —— **同一个模型的三种语法**

三者必须描述**同一个本体**，所以它们同时是「跨语法等价」的判据：任何一份写错，公理集合就对不上。
本体 IRI `http://www.semanticweb.org/onto/ontologies/2024/1/protege-basic`（**Protégé 的默认形态**：
本体 IRI + 实体的 `#` 片段；`basic.owl` 还带 `xml:base` 与默认 `xmlns="…#"`）。

`counts.axioms = 28` = 10 条 Declaration（3 类 + 2 对象属性 + 2 数据属性 + 3 个体）+ 3 条注解断言
+ 3 条类断言 + 2 条对象属性断言 + 2 条数据属性断言 + 8 条 domain/range。覆盖 brief 要求的五类：

| 类别 | 内容 |
|---|---|
| 类 | `Alarm` / `Device`（带 `rdfs:label`+`rdfs:comment` 两种语言）/ `Station` |
| 对象属性 | `locatedAt`（Device→Station）、`raises`（Device→Alarm），各带 `rdfs:domain`/`rdfs:range` |
| 数据属性 | `capacity`（→`xsd:decimal`）、`code`（→`xsd:string`），各带 domain/range |
| 个体 | `AL-001` / `INV-001` / `ST-001`（`owl:NamedIndividual` + 类断言） |
| 断言 | `ObjectPropertyAssertion`×2（`locatedAt`/`raises`）、`DataPropertyAssertion`×2（`capacity=40.0`、`code="ST-001"`） |
| 本体头 | `owl:versionInfo "1.0"^^xsd:decimal` |

口径（写下来免得下一波再猜）：

- **字符串字面量不写 `rdf:datatype="…XMLSchema#string"`**。Protégé/OWL API 对 `xsd:string` 写**纯字面量**；
  而 rdflib 7.6 **不**把 `"ST-001"^^xsd:string` 与 `"ST-001"` 归一（RDF 1.1 里同一个词项，rdflib 里不是），
  写显式 datatype 会让 `basic.owl ≅ basic.ttl` 假红。**这是判据口径，不是放松判据**。
- **`xsd:decimal` 保留 `rdf:datatype`**（`40.0` 在 Turtle 里就是 `xsd:decimal`，两侧一致）。
- **`basic.ofn` 的第三方判定器是缺的**：rdflib 读不了 Functional Syntax，OWL API 仍缺 `hppcrt`
  （`05 Q-20`）。所以 `.ofn` 只声称「**与我们自己的 Functional 读入自洽**」——由「三份公理集合逐项相同」
  这一条来判，不声称「被第三方验证」。

### 2.2 `collections.owl` —— `rdf:parseType="Collection"`（Protégé 写交/并/枚举的**唯一**写法）

| 结构 | 写法 | 说明 |
|---|---|---|
| `owl:intersectionOf` | `RotatingMachine ≡ Machine ⊓ ∃hasPart.Impeller` | 成员里既有原子类又有 `owl:Restriction` |
| `owl:unionOf` | `FaultSource ≡ Device ⊔ Station` | |
| `owl:oneOf` | `CriticalLevel ≡ {AL-001, AL-002}` | 成员用 `<rdf:Description rdf:about="…"/>`（OWL API 的写法） |
| 基数 | `Station ⊑ ≥1 hasDevice` / `≤8` / `=2` / 限定 `=4 onClass Device` | **四种**：`minCardinality`/`maxCardinality`/`cardinality`/`qualifiedCardinality`+`onClass` |

rdflib 7.6 解析：**62 三元组、零警告**（第三方背书成立）。
我们的读入：`ONTO-REF-001: rdf:parseType="Collection" 不在本实现的子集内（只支持 Resource）` @ `49:64`。

### 2.3 `annotations.owl` —— `xml:base` / `rdf:nodeID` / `owl:imports` / 隐式 IRI

- 本体头带 `owl:imports`（指向 `protege-basic`）+ `rdfs:label`/`rdfs:comment`（两种语言）；
- **共享空白节点**：`Wheel ≡ <genid7>`、`OldWheel ⊑ <genid7>`，`genid7` 是文件末尾的
  `<owl:Restriction rdf:nodeID="genid7">` 块（OWL API 对「被引用多次的匿名表达式」就是这么写的）；
- **隐式 IRI**：`hasPart`（对象属性）与 `Impeller`（类）**只出现在 restriction 里**，没有声明
  —— 这就是 AC-29b 第 (2) 条要判的东西；
- **`xml:base`**：`rdf:about="#OldWheel"` 是**唯一一处相对 IRI**，靠根元素的 `xml:base` 解析成绝对 IRI。
  实测 Protégé 默认写绝对 IRI，这一处是**为了 `xml:base` 可判定而按规范使用**（RDF/XML 允许，
  rdflib 解析成 `…protege-annotations#OldWheel`，零警告）——**不声称「Protégé 一定这么写」**。

rdflib 7.6 解析：**23 三元组、零警告**。我们的读入：**exit=0，18 公理**（`imports=1`），导出 functional
得到 8 条 `Declaration`，`Impeller`/`hasPart` 已自动补声明 —— D-2、D-3 两条都已修（base `9be0328`）。

### 2.4 `advanced.owl` —— OWL 2 的 8 个高级构造（brief #398）

**目的**：把 `02 §19.2` 里当时缺的 **2 个类表达式变体 + 6 个公理变体**各写一份**合法**的 Protégé 格式
样本，让「支持了没有」有可判的事实，而不是读注释数变体（缺陷 #29 的教训）。
八个结构 → RDF/XML 写法 → 模型变体（括号里是 `02 §19.2` 的变体名）：

| # | 结构（结构名必须出现在读不动时的 message 里） | 本文件的写法（Protégé/OWL API 形态） | 模型变体 |
|---|---|---|---|
| 1 | 类枚举（`owl:oneOf` + `rdf:parseType="Collection"`，成员是个体） | `<owl:Class><owl:oneOf rdf:parseType="Collection"><rdf:Description rdf:about="…#W-001"/>…` 作为 `CriticalPart` 的 `owl:equivalentClass` | `ObjectOneOf`（类表达式 17/18） |
| 2 | `owl:hasSelf` | `<owl:Restriction><owl:onProperty rdf:resource="…#connectedTo"/><owl:hasSelf rdf:datatype="…XMLSchema#boolean">true</owl:hasSelf>` 作为 `SelfConnected` 的 `owl:equivalentClass` | `ObjectHasSelf`（类表达式 18/18） |
| 3 | `owl:hasKey`（属性列表挂在类上） | `Wheel` 上的 `<owl:hasKey rdf:parseType="Collection"><rdf:Description rdf:about="…#hasSerialNumber"/>…` | 公理 `HasKey` |
| 4 | `NegativeObjectPropertyAssertion` | `<owl:NegativePropertyAssertion><owl:sourceIndividual…/><owl:assertionProperty…/><owl:targetIndividual…/>` | 公理 `NegativeObjectPropertyAssertion` |
| 5 | `NegativeDataPropertyAssertion` | 同上，但第三位是 `<owl:targetValue rdf:datatype="…#string">B-1970</owl:targetValue>` | 公理 `NegativeDataPropertyAssertion` |
| 6 | 数据类型定义 | `WheelDiameter owl:equivalentClass` 一个 `rdfs:Datatype`（`owl:onDatatype=xsd:decimal` + `owl:withRestrictions` 两个面 `minInclusive 15.0` / `maxInclusive 26.0`） | 公理 `DatatypeDefinition` |
| 7 | 等价数据属性 | `<owl:DatatypeProperty rdf:about="…#hasBatchCode"><owl:equivalentProperty rdf:resource="…#hasLotCode"/>` | 公理 `EquivalentDataProperties` |
| 8 | 不相交数据属性 | `<rdf:Description><rdf:type rdf:resource="…owl#AllDisjointProperties"/><owl:members rdf:parseType="Collection">…` | 公理 `DisjointDataProperties` |

**一处与 brief 措辞的出入（如实登记，不改判据）**：brief 写「`owl:datatypeDefinition`」，但 **OWL 2 RDF 映射表 16**
把 `DatatypeDefinition(DT DR)` 落成 `DT owl:equivalentClass DR`，**没有** `owl:datatypeDefinition` 这个谓词；
第三方佐证：rdflib 7.6 的 OWL 闭合词表里 `OWL.datatypeDefinition` 直接抛 `AttributeError: term 'datatypeDefinition'
not in namespace`。所以本文件按映射表写 `owl:equivalentClass`，`check_advanced.py` 的 C23 反过来断言「图中
**不**出现 `owl:datatypeDefinition`」。**事实是同一个公理**（`DatatypeDefinition`），只是序列化形态按规范。

**规模**（口径：数枚举变体，不 grep 关键字）：18 条 `Declaration`（6 类 + 3 对象属性 + 3 数据属性
+ 5 个体 + 1 数据类型）+ 30 条其余公理（1 `SubClassOf` / 2 `EquivalentClasses` / 1 `HasKey` / 2 否定断言
/ 1 `DatatypeDefinition` / 1 `EquivalentDataProperties` / 1 `DisjointDataProperties` / 6 属性 domain·range
/ 5 数据属性 domain·range / 1 `SymmetricObjectProperty` / 5 `ClassAssertion` / 2 对象断言 / 2 数据断言）
= **预期 48 公理**（这是**模型补齐后**的目标值，不是今天的实测值——今天 L0 红，公理数测不出来）。

**第三方（rdflib 7.6.0）**：`Graph().parse(…, format="xml")` ⇒ **85 三元组、零警告**，56 个 IRI
**全部绝对**（rdflib 不实现 `xml:base`，所以本文件不用相对 IRI——@owl-rdf #394/#395 的实测结论）。

**我们的读入（今天）**：`ONTO-REF-001` ×18，exit=1，**无 panic**；点名了 8 个结构里的 **6 个**
（`oneOf`、`hasKey`、`NegativePropertyAssertion`×2、`AllDisjointProperties`、`rdfs:Datatype`+`xsd:minInclusive`）。
**两个没点名**：`hasSelf`（被 D-4 吃掉了）与 `equivalentProperty`（被 D-5 静默读成了别的公理）。

## 3. 本波实测到的缺陷（都不在 `tests/fixtures/protege/**`，如实登记）

| 编号 | 现象 | 定位 | 归属 / 当前状态 |
|---|---|---|---|
| **D-1** | `rdf:parseType="Collection"` 一律报 `ONTO-REF-001` | `collections.owl` 的 `intersectionOf` / `unionOf` / `oneOf` | `crates/onto-owl/src/rdfxml.rs`（@owl-rdf #383 DONE(1)）。**已修一半**：`intersectionOf`/`unionOf`/数据侧 `oneOf` 现在能读；**剩下的红**是*类位置*的 `owl:oneOf`（`ObjectOneOf` 不在 16 个类表达式变体内）——要改 `model.rs`（brief #397 / @owl-model） |
| **D-2** | 根元素上的 `xml:base` 不生效（`read_document` 把 `<rdf:RDF …>` 的 attrs 整个忽略） | `annotations.owl` 的 `rdf:about="#OldWheel"` | 同上（#383 DONE(3)）。**已修**：本波实测 `annotations.owl` exit=0 |
| **D-3** | 隐式 IRI 不补 `Declaration`（`hasPart`/`Impeller` 只在 restriction 里） | 探针放 `target/`，不入库 | 同上（#383 DONE(2)）。**已修**：本波实测导出 functional 得 8 条 `Declaration`，两者都在 |
| **D-4（新）** | **`fail()` 级诊断被去重吃掉，结构名消失**：`dedup_diags` 按 `(code, subject)` 去重，而 `fail()` **不设 subject** ⇒ 同一文档里所有 `fail()` 诊断塌成第一条。`advanced.owl` 里第一条是 `oneOf`，于是「`owl:Restriction _:g3 上找不到 someValuesFrom/allValuesFrom/hasValue/基数谓词`」这条被丢掉，**`owl:hasSelf` 在整个输出里一次都没出现** ⇒ 违反 R3「message 写明缺哪种结构」 | `crates/onto-owl/src/turtle.rs:403-406`（`dedup_diags`）+ `:1804`（`fail` 不设 subject）；对照 `fail_unmapped` 设了 subject 所以逐条都在 | @owl-rdf / @owl-model。**修法**：`fail` 也给 subject（如 `self.fail_at(term, …)`），或去重键改成 `(code, subject, message)`。复现：`advanced.owl` 输出里 `grep -c hasSelf` = **0**；单写一条 hasSelf 的最小文件却能报出来（见 §4 第 6 条） |
| **D-5（新）** | **`owl:equivalentProperty` 静默读成 `EquivalentObjectProperties`**：读入器不看声明，凡 `A owl:equivalentProperty B` 一律落 `EquivalentObjectProperties`；两端都是 `owl:DatatypeProperty` 时公理类型就**错了**，且**不报码**（既非丢弃也非点名的第三种坏形态：静默错类型） | `crates/onto-owl/src/turtle.rs:2768-2800`（4.9 节 `owl:equivalentProperty`） | @owl-model（brief #397 加 `EquivalentDataProperties` 时按**声明**消歧：两端皆 `DatatypeProperty` ⇒ 数据侧）。复现：`target/fxprobe/eqdp.owl` 两个 DatatypeProperty + `owl:equivalentProperty` ⇒ 导出 functional 得 `EquivalentObjectProperties(<urn:t#a> <urn:t#b>)`，`exit=0`、零诊断 |

**D-2 的历史修法提示**（已落地，留着给后来者）：`read_document` 里根元素的 `attrs` 交给 `node_element`
的前半段处理（或至少把 `xml:base` 提出来塞进 `self.base`）。`crates/**` 是 LOCK，本目录一个字不改。

## 4. 复跑（只读探针；产物落 `target/`，**不落 `/tmp`**）

> `--out` 必须落在 `--root` 内（`ONTO-SEC-001` 越界检查，沙箱行为正确）：写 `/tmp/...` 会 exit=5。
> 这也是 `04 §二「路径」` 那条坑的同一件事。

```bash
cd "$(pwd -P)"                       # 符号链接会让 --root 规范化后判定越界（04 §二）
ONTO=$PWD/target/release/onto
S=tests/fixtures/protege
D=target/fxprobe24; mkdir -p $D

# 1) L0 可读（4 绿 2 红；红的各带确定码并点名缺的结构；连跑两次逐字节相同）
for f in basic.owl annotations.owl collections.owl advanced.owl; do
  $ONTO owl import --format rdfxml $S/$f > $D/$f.out 2>&1; echo "$f exit=$?"
done
$ONTO owl import --format turtle     $S/basic.ttl; echo "basic.ttl exit=$?"
$ONTO owl import --format functional $S/basic.ofn; echo "basic.ofn exit=$?"
#   期望（base 9be0328）：basic.* 三份 counts 逐项相同（axioms=28）；annotations.owl exit=0（18 公理）；
#         collections.owl exit=1 且点名 ObjectOneOf；advanced.owl exit=1、18 条 ONTO-REF-001、8 结构点名 6 个

# 2) L1 往返保真（读→写→再读：公理集合 + IRI 集合）
for fmt in rdfxml turtle functional; do
  $ONTO owl export --format $fmt $S/basic.owl --out $D/from-owl.$fmt
  $ONTO owl export --format $fmt $S/basic.ttl --out $D/from-ttl.$fmt
done
$ONTO owl diff $S/basic.ofn $D/from-owl.functional    # 期望 total_changes=0、added/removed 皆 []
$ONTO owl diff $S/basic.ofn $D/from-ttl.functional    # 同上（三种语法 0 差异）
$ONTO owl export --format rdfxml $S/basic.owl --out $D/again.rdfxml   # R4
cmp -s $D/from-owl.rdfxml $D/again.rdfxml && echo "两次导出逐字节相同"

#   2b) annotations.owl（xml:base / 共享 rdf:nodeID / 隐式 IRI）的 L1
$ONTO owl export --format rdfxml $S/annotations.owl --out $D/ann.rdfxml
$ONTO owl import --format rdfxml $D/ann.rdfxml | head -1        # 再导入 exit=0，counts 与首次相同
$ONTO owl diff $S/annotations.owl $D/ann.rdfxml --summary       # 期望 empty: true（公理集合与 IRI 集合一致）
#   但「产物与原文件 rdflib 图同构」**判不了**（isomorphic=False），三条原因见 §5 第 7 条（D-6）

# 3) 第三方（rdflib 7.6）：零警告 + IRI 集合 + 图同构（basic.* 三份可判）
python3 - <<'RD'
import warnings
from rdflib import Graph, URIRef
import rdflib.compare as cmp
def load(f, fmt):
    with warnings.catch_warnings(record=True) as w:
        warnings.simplefilter("always")
        g = Graph().parse(f, format=fmt)
    return g, len(w)
owl, _ = load("tests/fixtures/protege/basic.owl", "xml")
ttl, _ = load("tests/fixtures/protege/basic.ttl", "turtle")
for f, fmt in [("tests/fixtures/protege/basic.owl", "xml"),
               ("tests/fixtures/protege/basic.ttl", "turtle"),
               ("tests/fixtures/protege/collections.owl", "xml"),
               ("tests/fixtures/protege/annotations.owl", "xml"),
               ("tests/fixtures/protege/advanced.owl", "xml")]:
    g, nw = load(f, fmt)
    print(f, "triples=", len(g), "warnings=", nw)
print("basic.owl isomorphic basic.ttl:", cmp.isomorphic(owl, ttl),
      "| n_iris=", len({str(n) for t in owl for n in t if isinstance(n, URIRef)}))
RD
#   期望：30 / 30 / 62 / 23 / 85 三元组，warning 全 0，isomorphic=True，n_iris=24

# 4) advanced.owl 的样本自检（37 条用例；**取证用，不是判据**）
python3 $S/check_advanced.py            # 期望 37/37 PASS, 0 RED | triples=85（exit=0）

# 5) 「37 条能红」实证：改坏一份副本，用例必须红（副本落 target/，不入库）
python3 - <<'RD'
s = open("tests/fixtures/protege/advanced.owl").read()
open("target/fxprobe24/m1.owl", "w").write(s.replace(">true</owl:hasSelf>", ">false</owl:hasSelf>"))
open("target/fxprobe24/m2.owl", "w").write(s.replace(
    '<rdf:Description rdf:about="http://www.semanticweb.org/onto/ontologies/2024/3/protege-advanced#W-001"/>',
    '<rdf:Description>W-001</rdf:Description>', 1))
open("target/fxprobe24/m3.owl", "w").write(s.replace(
    "2024/3/protege-advanced#hasSerialNumber\"/>", "2024/3/protege-advanced#Rim\"/>", 1))
RD
for m in 1 2 3; do python3 $S/check_advanced.py $D/m$m.owl > $D/m$m.out 2>&1; echo "M$m exit=$? $(tail -1 $D/m$m.out)"; done
#   期望：M1 红 C10（hasSelf 值不是 true）/ M2 红 C6+C7（oneOf 成员不是 IRI）/ M3 红 C15（hasKey 成员是类）

# 6) D-4 的复现（hasSelf 的结构名被去重吃掉）
cat > $D/self.owl <<'RD'
<rdf:RDF xmlns="urn:t#" xml:base="urn:t"
     xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Ontology rdf:about="urn:t"/>
  <owl:Class rdf:about="urn:t#B"><owl:equivalentClass><owl:Restriction>
      <owl:onProperty rdf:resource="urn:t#p"/>
      <owl:hasSelf rdf:datatype="http://www.w3.org/2001/XMLSchema#boolean">true</owl:hasSelf>
  </owl:Restriction></owl:equivalentClass></owl:Class>
  <owl:ObjectProperty rdf:about="urn:t#p"/>
</rdf:RDF>
RD
$ONTO owl import --format rdfxml $D/self.owl 2>&1 | grep -c hasSelf   # 期望 0：结构名一次都没出现
grep -c hasSelf $D/advanced.owl.out                                   # 同样 0

# 7) D-5 的复现（equivalentProperty 不看声明）
cat > $D/eqdp.owl <<'RD'
<rdf:RDF xmlns="urn:t#" xml:base="urn:t"
     xmlns:rdf="http://www.w3.org/1999/02/22-rdf-syntax-ns#" xmlns:owl="http://www.w3.org/2002/07/owl#">
  <owl:Ontology rdf:about="urn:t"/>
  <owl:DatatypeProperty rdf:about="urn:t#a"><owl:equivalentProperty rdf:resource="urn:t#b"/></owl:DatatypeProperty>
  <owl:DatatypeProperty rdf:about="urn:t#b"/>
</rdf:RDF>
RD
$ONTO owl export --format functional $D/eqdp.owl | head -1   # exit=0、零诊断
grep Equivalent out/model.ofn                                # 期望 EquivalentObjectProperties（类型错）

# 8) 自证「不是我们导出的」：6 个样本一份都不含写出器痕迹
grep -l "由 onto-owl 写出" $S/*.owl $S/*.ttl $S/*.ofn | wc -l    # 期望 0
```

## 5. 未做 / 边界（如实）

1. **L1/L2 对 `collections.owl` 与 `advanced.owl` 是 NOT-RUN**（L0 红）。**没有**用「去掉
   `parseType`/`nodeID` 的替代样本」冒充它们，也没有把 `advanced.owl` 拆成「当前能读的那几块」
   —— 那等于把判据改松（`04 §一 第 6 条`）。等 `model.rs` 补齐 8 个变体（brief #397）后，
   这两个样本的 L1/L2 自动变可判，**判据一个字不用改**。
2. **单文件行数超过 `tests/fixtures/README.md §10.2` 的 40 行上限**（`basic.owl` 48 / `collections.owl` 93 /
   `advanced.owl` 127）：Protégé 的 RDF/XML 是「一行一个属性元素」，且 IRI 是全限定长 IRI；压到 40 行
   只能靠自定义前缀（那不是 Protégé 的输出形态）。**这是已登记的例外**，与 `render/large-2001.onto` 同类。
3. **不声称「Protégé 打开后语义不丢」**：判据是五级里的 L0/L1/L2；`02 §19.3.1` 的「六条兼容要求」
   里第 5/6 条（`owl:Restriction` 结构、空白节点只承载匿名类表达式）需要 OWL 2 结构映射判定器，
   而它仍缺 `hppcrt`（`05 Q-20`）。**本目录不提供、也不声称**该级证据。
4. **`owl:imports` 只验了「读得出、写得回」**（`imports=1`），**没有**验「自动加载被导入的本体」
   —— 那是 `model.rs` 的能力缺口（@lead #382 第③条），不是样本能证明的。
5. **`basic.ofn` 没有第三方判定器**（见 §2.1 最后一条）。想升级判定器：装 OWL API 4.5.29 + `hppcrt`
   （`05 Q-20`），不是改样本。
6. **`advanced.owl` 的 48 公理是「预期值」不是实测值**：今天 L0 红，公理数测不出来；18 条 Declaration
   与 30 条其余公理是逐条数出来的，等 #397 落地后必须用 `owl import` 的 `counts.axioms` 复核对账。
7. **D-6：L1 的「产物与原文件图同构」与 L2 的「隐式 IRI 补 `Declaration`」在数值上互斥**
   （补声明必然多三元组）。`annotations.owl` 实测：产物 28 三元组 / 原文件 23，`isomorphic=False`，
   三条差异都可指名——(a) **+5 条补的 `Declaration`**（L2 要求的，不是损失）；(b) 原文件用**一个共享
   空白节点** `genid7` 同时承载 `Wheel ≡ ∃hasPart.Impeller` 与 `OldWheel ⊑ ∃hasPart.Impeller`，
   产物写成**两个结构相同但不同的 bnode**（OWL 2 里匿名表达式无身份，语义等价，但图不同构）；
   (c) `EquivalentClasses` 的**方向**：原文件 `Wheel owl:equivalentClass genid7`，产物
   `_:g0 owl:equivalentClass Wheel`。→ 判据要写「原图 ⊆ 产物图，且差集 ⊆ {补的 `Declaration`}，
   空白节点按结构签名归一」；照字面判必假红（**判据口径问题，不是产品缺陷**）。
   本目录不改判据，只登记事实。
8. **给 @acceptance（brief #385）的判据口径建议**（我不是判据的 OWN，只提口径）：
   - L0 的「读不动」要判**三件事**：`exit=1` **且** `code ∈ {ONTO-REF-001, ONTO-PARSE-001}` **且**
     message 含缺失结构名（`rdf:parseType="Collection"` / `xml:base` / `owl:hasSelf`）。只判
     「退出码非 0」会把 `exit=2`（用法错误）也算过。
   - L0 还要防**静默错类型**（D-5）：`equivalentProperty` 两端都是 `DatatypeProperty` 却被读成
     `EquivalentObjectProperties` 时是 `exit=0` 且零诊断 —— 只看退出码会把它算绿。
   - L1 的「公理集合一致」用 `onto owl diff --summary` 的 `total_changes`（结构化字段），
     **不要**解析中文话术。
   - 「第三方零警告」用 `warnings.catch_warnings(record=True)` 计数，`>0` 即红（rdflib 的
     `parse` 默认把非法 IRI 降级成 warning，不抛异常）。
   - L2 的「四类声明齐全」是**计数**（`Declaration(Class|ObjectProperty|DataProperty|NamedIndividual)` 各 ≥1），
     不是「出现字符串」——`basic.*` 实测 3/2/2/3。
