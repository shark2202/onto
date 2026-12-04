# `tests/fixtures/protege/` —— Protégé 亲手写的样本（AC-29b 取材表）

> 本文件是 **取材表 + 实测记录**，不是判据。判据在 `04 AC-29b`、`02 §19.3.0` / `§19.3.1`。
> 5 个样本**全部手写**，一个字节都不是 `onto owl export` 的产物 —— 自产自测只能证明自洽，
> 不能证明兼容（@lead 在 #382 已实测出「我们导出的文件我们能读」而 Protégé 写的一个都读不了）。

## 0. 一句话结论（先读这段，否则会误读下表）

**L0 可读：3/5**。三个 `basic.*`（同一模型的三种语法）今天**能读入**且**公理集合与 IRI 集合逐项一致**；
`collections.owl` 与 `annotations.owl` 今天**读不动**，但**不是崩溃、不是静默丢** —— 各报一条确定码并
点名缺哪种结构（R3 的正确行为）。两条红分别卡在 `02 §19.3.1` 的两个承诺上，都是 `@owl-rdf`
brief #383 的 DONE 项，**不在本 OWN**。

| 样本 | 语法 | 行数 | L0 可读 | L1 往返保真 | L2 结构等价 | L3/L4 |
|---|---|---|---|---|---|---|
| `basic.owl` | RDF/XML | 48 | **PASS** exit=0，28 公理 | **PASS** | **PASS** | **不承诺** |
| `basic.ttl` | Turtle | 45 | **PASS** exit=0，28 公理 | **PASS** | **PASS** | **不承诺** |
| `basic.ofn` | Functional | 44 | **PASS** exit=0，28 公理 | **PASS** | **PASS** | **不承诺** |
| `collections.owl` | RDF/XML | 93 | **FAIL（明确报码）** `ONTO-REF-001` @ `49:64` | **NOT-RUN** | **NOT-RUN** | **不承诺** |
| `annotations.owl` | RDF/XML | 38 | **FAIL（明确报码）** `ONTO-PARSE-001` @ `19:38` | **NOT-RUN** | **NOT-RUN** | **不承诺** |

三态按 `04 §5`：**PASS / FAIL / NOT-RUN**。上游没产出（L0 红）⇒ 下游记 **NOT-RUN**，不记 FAIL
（「没测到」≠「测了不对」）。**L3 语义（推理）/ L4 GUI 明确不承诺**——`02 §19.3.0` 的五级里这两级
不在「兼容」的词义内（NG-01、NG-04），本目录也不提供它们的任何证据。

## 1. AC-29b → 文件（逐条）

判据原文见 `04` 的 AC-29b 行；基准是 `02 §19.3.0` 的五级。

| AC-29b 条款 | 由谁提供 | 实测（本机 base `7d19c78`，release 构建） |
|---|---|---|
| (1) 必须能读入（或**明确报 NOT-RUN 并写明缺哪种结构**，不许崩溃） | 5 个样本 | 3 个 exit=0；2 个 exit=1 且 message 点名缺的结构（见 §3 的 D-1/D-2）；**无 panic、无栈回溯** |
| (2) 隐式出现的 IRI 必须自动补 `Declaration` | `annotations.owl`（`hasPart`/`Impeller` 只在 restriction 里出现）+ `collections.owl`（`hasDevice`/`hasPart` 有声明，`Impeller` 只在 restriction 里） | **未落地（见 D-3）**：探针实测 `hasPart`/`Impeller` **没有** `Declaration`，再导入时报 2 条 `ONTO-REF-001`「被引用但未声明」 |
| (3) 往返后公理集合与 IRI 集合一致 | `basic.*` 三份（同一模型三种语法） | **PASS**：`total_changes=0`、`n_iris=24` 三份完全相同、图同构 |
| (4) 禁止只测自己导出的文件 | 本目录全部 | 5/5 手写；**没有一份**是 `onto export` 产物（§4 给了自证命令） |
| 第三方工具读通 | `basic.owl` / `basic.ttl`（rdflib 7.6） | **PASS**：两份各 **30 三元组、零警告**，且 `rdflib.compare.isomorphic == True`。`basic.ofn` 的第三方判定器**不存在**（05 Q-20：OWL API 缺 `hppcrt`）⇒ 只声称「自洽」，见 §2 |

## 2. 五个样本各是什么（以及为什么长这样）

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

rdflib 7.6 解析：**23 三元组、零警告**。我们的读入：`ONTO-PARSE-001: 相对 IRI #OldWheel 没有
xml:base 可解析` @ `19:38`。

## 3. 本波实测到的三条缺陷（都不在 `tests/fixtures/protege/**`，如实登记）

| 编号 | 现象 | 定位 | 归属 |
|---|---|---|---|
| **D-1** | `rdf:parseType="Collection"` 一律报 `ONTO-REF-001` | `collections.owl:49:64`（`owl:intersectionOf` 那一行）；`unionOf`/`oneOf` 同样 | `crates/onto-owl/src/rdfxml.rs`（@owl-rdf，brief #383 DONE(1)） |
| **D-2** | **根元素上的 `xml:base` 不生效**：解析器只从**节点元素**的 `attrs` 里取 `xml:base`（`rdfxml.rs` 的 `node_element`/`property_element` 各有 `if key == "xml:base"`），而 `read_document` 处理 `<rdf:RDF …>` 时把 `attrs` 整个忽略（`Some(XmlEvent::Start { name, empty, .. })`）⇒ 根上声明的 `xml:base` 被丢弃，相对 IRI 一律「没有 xml:base 可解析」。**Protégé 恰恰把 `xml:base` 写在根元素上** | `annotations.owl:19:38` | 同上（#383 DONE(3)） |
| **D-3** | **隐式 IRI 不补 `Declaration`**：`hasPart`/`Impeller` 只在 restriction 里出现，导出 functional 时 6 条 `Declaration` 里没有它们 ⇒「导出→再导入」在闭世界下报 2 条 `ONTO-REF-001 被引用但未声明` | 探针见 §5 第 5 条（**探针放在 `target/`，不入库**：入不了 L0 的样本没法当判据） | 同上（#383 DONE(2)） |

**D-2 的修法提示**（一行级别，@owl-rdf 参考）：`read_document` 里根元素的 `attrs` 交给
`node_element` 的前半段处理（或至少把 `xml:base` 提出来塞进 `self.base`），否则「支持 `xml:base`」
只支持了「写在节点元素上的」那一半。**我不改**：`crates/**` 是 LOCK。

## 4. 复跑（只读探针；产物落 `target/`，**不落 `/tmp`**）

> `--out` 必须落在 `--root` 内（`ONTO-SEC-001` 越界检查，沙箱行为正确）：写 `/tmp/...` 会 exit=5。
> 这也是 `04 §二「路径」` 那条坑的同一件事。

```bash
cd "$(pwd -P)"                       # 符号链接会让 --root 规范化后判定越界（04 §二）
ONTO=$PWD/target/release/onto
S=tests/fixtures/protege
D=target/fxprobe23; mkdir -p $D

# 1) L0 可读（3 绿 2 红，红的各带确定码 + 位置；连跑两次逐字节相同）
for f in basic.owl collections.owl annotations.owl; do
  $ONTO owl import --format rdfxml $S/$f; echo "$f exit=$?"
done
$ONTO owl import --format turtle     $S/basic.ttl; echo "basic.ttl exit=$?"
$ONTO owl import --format functional $S/basic.ofn; echo "basic.ofn exit=$?"
#   期望：basic.* 三份 counts 逐项相同（axioms=28）；collections.owl=1 条 ONTO-REF-001；
#         annotations.owl=1 条 ONTO-PARSE-001

# 2) L1 往返保真（读→写→再读：公理集合 + IRI 集合）
for fmt in rdfxml turtle functional; do
  $ONTO owl export --format $fmt $S/basic.owl --out $D/from-owl.$fmt
  $ONTO owl export --format $fmt $S/basic.ttl --out $D/from-ttl.$fmt
done
$ONTO owl diff $S/basic.ofn $D/from-owl.functional    # 期望 total_changes=0、added/removed 皆 []
$ONTO owl diff $S/basic.ofn $D/from-ttl.functional    # 同上（三种语法 0 差异）
$ONTO owl export --format rdfxml $S/basic.owl --out $D/again.rdfxml   # R4
cmp -s $D/from-owl.rdfxml $D/again.rdfxml && echo "两次导出逐字节相同"

# 3) 第三方（rdflib 7.6）：零警告 + 图同构 + IRI 集合一致
python3 - <<'PY'
import warnings
from rdflib import Graph, URIRef
import rdflib.compare as cmp
def load(f, fmt):
    with warnings.catch_warnings(record=True) as w:
        warnings.simplefilter("always")
        g = Graph().parse(f, format=fmt)
    return g, len(w)
def iris(g):
    return {str(n) for t in g for n in t if isinstance(n, URIRef)}
owl, _ = load("tests/fixtures/protege/basic.owl", "xml")
ttl, _ = load("tests/fixtures/protege/basic.ttl", "turtle")
for f, fmt in [("tests/fixtures/protege/basic.owl", "xml"),
               ("tests/fixtures/protege/basic.ttl", "turtle"),
               ("tests/fixtures/protege/collections.owl", "xml"),
               ("tests/fixtures/protege/annotations.owl", "xml")]:
    g, nw = load(f, fmt)
    print(f, "triples=", len(g), "warnings=", nw)
print("basic.owl ≅ basic.ttl:", cmp.isomorphic(owl, ttl), "| n_iris=", len(iris(owl)))
PY
#   期望：30 / 30 / 62 / 23 三元组，warning 全 0，isomorphic=True，n_iris=24

# 4) 自证「不是我们导出的」：5 个样本里没有一份带写出器的痕迹
grep -L "由 onto-owl 写出" $S/* 2>/dev/null | wc -l    # 期望 5（一份都不含）

# 5) D-3 的探针（同一份 annotations 内容，换成绝对 IRI + 内联 restriction，**不入库**）
#    期望：imports=1 能读入、15 公理，但 6 条 Declaration 里没有 hasPart/Impeller ⇒ 再导入报 2 条 ONTO-REF-001
```

## 5. 未做 / 边界（如实）

1. **L1/L2 对 `collections.owl` 与 `annotations.owl` 是 NOT-RUN**（L0 红）。**没有**用「去掉
   `parseType`/`nodeID` 的替代样本」冒充它们 —— 那等于把判据改松（`04 §一 第 6 条`）。
2. **单文件行数超过 `tests/fixtures/README.md §10.2` 的 40 行上限**（`basic.owl` 48 / `collections.owl` 93…）：
   Protégé 的 RDF/XML 是「一行一个属性元素」，且 IRI 是全限定长 IRI；压到 40 行只能靠自定义前缀
   （那不是 Protégé 的输出形态）。**这是已登记的例外**，与 `render/large-2001.onto` 同类。
3. **不声称「Protégé 打开后语义不丢」**：判据是底下五级里的 L0/L1/L2；`02 §19.3.1` 的「六条兼容要求」
   里第 5/6 条（`owl:Restriction` 结构、空白节点只承载匿名类表达式）需要 OWL 2 结构映射判定器，
   而它仍缺 `hppcrt`（`05 Q-20`）。**本目录不提供、也不声称**该级证据。
4. **`owl:imports` 只验了「读得出、写得回」**（`imports=1`），**没有**验「自动加载被导入的本体」
   —— 那是 `model.rs` 的能力缺口（@lead #382 第③条），不是样本能证明的。
5. **`basic.ofn` 没有第三方判定器**（见 §2.1 最后一条）。想升级判定器：装 OWL API 4.5.29 + `hppcrt`
   （`05 Q-20`），不是改样本。
6. **给 @acceptance（brief #385）的判据口径建议**（我不是判据的 OWN，只提口径）：
   - L0 的「读不动」要判**三件事**：`exit=1` **且** `code ∈ {ONTO-REF-001, ONTO-PARSE-001}` **且**
     message 含缺失结构名（`rdf:parseType="Collection"` / `xml:base`）。只判「退出码非 0」会把
     `exit=2`（用法错误）也算过。
   - L1 的「公理集合一致」用 `onto owl diff --summary` 的 `total_changes`（结构化字段），
     **不要**解析中文话术。
   - 「第三方零警告」用 `warnings.catch_warnings(record=True)` 计数，`>0` 即红（rdflib 的
     `parse` 默认把非法 IRI 降级成 warning，不抛异常）。
   - L2 的「四类声明齐全」是**计数**（`Declaration(Class|ObjectProperty|DataProperty|NamedIndividual)` 各 ≥1），
     不是「出现字符串」——`basic.*` 实测 3/2/2/3。
