#!/usr/bin/env python3
"""`advanced.owl` 的样本自检（**取证用，不是判据**；判据在 `04 AC-29b` / `02 §19.3.0`）。

它只回答一个问题：这份手写样本是不是**真的**按 OWL 2 RDF 映射写出了那 8 个结构，
且能被第三方 RDF 处理器零警告解析。不判我们自己的 reader 能不能读（那由 `onto owl import` 判）。

用 rdflib（第三方，非本项目）当裁判：`python3 tests/fixtures/protege/check_advanced.py`
退出码 0 = 全部用例通过；1 = 有用例红（逐条打印）。
"""

from __future__ import annotations

import sys
import warnings

from rdflib import Graph, Literal, URIRef
from rdflib.namespace import OWL, RDF, RDFS, XSD

BASE = "http://www.semanticweb.org/onto/ontologies/2024/3/protege-advanced#"
# 第一个参数可覆盖样本路径（「能红」实证用：改坏一份副本 → 用例必须红）。
FILE = sys.argv[1] if len(sys.argv) > 1 else "tests/fixtures/protege/advanced.owl"

CASES: list[tuple[str, bool, str]] = []


def check(name: str, ok: bool, detail: str = "") -> None:
    CASES.append((name, bool(ok), detail))


def one(graph: Graph, subject, predicate) -> object | None:
    objects = list(graph.objects(subject, predicate))
    return objects[0] if len(objects) == 1 else None


def read_list(graph: Graph, head) -> list:
    """rdf:first/rdf:rest 链展开；非法链返回空列表（由用例判红）。"""
    items, seen = [], set()
    while head is not None and head != RDF.nil:
        if head in seen:
            return []
        seen.add(head)
        first = one(graph, head, RDF.first)
        rest = one(graph, head, RDF.rest)
        if first is None or rest is None:
            return []
        items.append(first)
        head = rest
    return items


def subject_of(graph: Graph, predicate, obj) -> list:
    return list(graph.subjects(predicate, obj))


def main() -> int:
    with warnings.catch_warnings(record=True) as caught:
        warnings.simplefilter("always")
        try:
            graph = Graph().parse(FILE, format="xml")
        except Exception as error:  # noqa: BLE001 - 解析失败就是红
            print(f"RED  rdflib 解析失败：{error}")
            return 1
    check(
        "C0 第三方解析零警告",
        not caught,
        f"warnings={len(caught)}" + "".join(f" [{w.category.__name__}] {w.message}" for w in caught),
    )

    # —— 全局：本体头 / IRI 绝对 / 声明齐全 ——
    headers = list(graph.subjects(RDF.type, OWL.Ontology))
    check("C1 恰有一个 owl:Ontology 头", len(headers) == 1, f"headers={len(headers)}")

    iris = {str(node) for triple in graph for node in triple if isinstance(node, URIRef)}
    relative = sorted(i for i in iris if not i.startswith("http"))
    check("C2 IRI 全部绝对（rdflib 7.6 不实现 xml:base）", not relative, f"relative={relative}")

    declarations = {
        OWL.Class: {"CriticalPart", "Impeller", "Rim", "SelfConnected", "Wheel", "WheelHub"},
        OWL.ObjectProperty: {"connectedTo", "hasHub", "hasPart"},
        OWL.DatatypeProperty: {"hasBatchCode", "hasLotCode", "hasSerialNumber"},
        OWL.NamedIndividual: {"HUB-9", "R-01", "W-001", "W-002", "W-003"},
    }
    for kind, names in declarations.items():
        missing = sorted(
            n for n in names if (URIRef(BASE + n), RDF.type, kind) not in graph
        )
        check(f"C3 声明齐全 {kind.split('#')[-1]}（{len(names)} 个）", not missing, f"missing={missing}")
    check(
        "C4 WheelDiameter 声明为 rdfs:Datatype",
        (URIRef(BASE + "WheelDiameter"), RDF.type, RDFS.Datatype) in graph,
    )

    # —— (1) ObjectOneOf：类位置的 owl:oneOf + parseType="Collection" ——
    one_of_nodes = list(graph.subject_objects(OWL.oneOf))
    check("C5 owl:oneOf 恰一处", len(one_of_nodes) == 1, f"count={len(one_of_nodes)}")
    if one_of_nodes:
        enum_class, head = one_of_nodes[0]
        members = read_list(graph, head)
        check(
            "C6 oneOf 的 rdf:List 有 2 个成员且是 IRI（个体，不是字面量/空白节点）",
            len(members) == 2 and all(isinstance(m, URIRef) for m in members),
            f"members={[str(m) for m in members]}",
        )
        check(
            "C7 成员恰是 {W-001, W-002}",
            {str(m) for m in members} == {BASE + "W-001", BASE + "W-002"},
            f"members={sorted(str(m) for m in members)}",
        )
        check(
            "C8 oneOf 位于类位置：口是 CriticalPart 的 owl:equivalentClass 且匿名类 rdf:type owl:Class",
            (URIRef(BASE + "CriticalPart"), OWL.equivalentClass, enum_class) in graph
            and (enum_class, RDF.type, OWL.Class) in graph,
            f"enum_host={enum_class}",
        )

    # —— (2) ObjectHasSelf：owl:hasSelf "true"^^xsd:boolean ——
    self_props = list(graph.subject_objects(OWL.hasSelf))
    check("C9 owl:hasSelf 恰一处", len(self_props) == 1, f"count={len(self_props)}")
    if self_props:
        restriction, value = self_props[0]
        check(
            "C10 hasSelf 的值是 \"true\"^^xsd:boolean",
            isinstance(value, Literal)
            and str(value) == "true"
            and value.datatype == XSD.boolean,
            f"value={value!r} datatype={getattr(value, 'datatype', None)}",
        )
        check(
            "C11 hasSelf 挂在 owl:Restriction 上且 onProperty=connectedTo",
            (restriction, RDF.type, OWL.Restriction) in graph
            and one(graph, restriction, OWL.onProperty) == URIRef(BASE + "connectedTo"),
            f"restriction={restriction}",
        )
        check(
            "C12 该 restriction 是 SelfConnected 的 equivalentClass",
            (URIRef(BASE + "SelfConnected"), OWL.equivalentClass, restriction) in graph,
        )

    # —— (3) HasKey：类上的 owl:hasKey + Collection（属性列表） ——
    keys = list(graph.subject_objects(OWL.hasKey))
    check("C13 owl:hasKey 恰一处", len(keys) == 1, f"count={len(keys)}")
    if keys:
        key_class, head = keys[0]
        key_props = read_list(graph, head)
        check(
            "C14 hasKey 挂在 Wheel 上且列表是 2 个属性 IRI",
            key_class == URIRef(BASE + "Wheel")
            and len(key_props) == 2
            and all(isinstance(p, URIRef) for p in key_props),
            f"class={key_class} props={[str(p) for p in key_props]}",
        )
        check(
            "C15 hasKey 的成员恰是 {hasSerialNumber, hasBatchCode} 且都已声明为 DatatypeProperty",
            {str(p) for p in key_props} == {BASE + "hasSerialNumber", BASE + "hasBatchCode"}
            and all((p, RDF.type, OWL.DatatypeProperty) in graph for p in key_props),
            f"props={sorted(str(p) for p in key_props)}",
        )
        check(
            "C16 hasKey 是**成语**（不写成具体化 owl:Axiom 节点）",
            not list(graph.subjects(RDF.type, OWL.Axiom)),
        )

    # —— (4)(5) 两类否定断言 ——
    negatives = list(graph.subjects(RDF.type, OWL.NegativePropertyAssertion))
    check("C17 两条 owl:NegativePropertyAssertion", len(negatives) == 2, f"count={len(negatives)}")
    object_negatives = [n for n in negatives if list(graph.objects(n, OWL.targetIndividual))]
    data_negatives = [n for n in negatives if list(graph.objects(n, OWL.targetValue))]
    check(
        "C18 对象否定断言 1 条 / 数据否定断言 1 条（互相不串，targetIndividual 与 targetValue 不同时出现）",
        len(object_negatives) == 1 and len(data_negatives) == 1,
        f"object={len(object_negatives)} data={len(data_negatives)}",
    )
    if object_negatives:
        n = object_negatives[0]
        check(
            "C19 NegativeObjectPropertyAssertion(hasPart, W-001, R-01)",
            one(graph, n, OWL.sourceIndividual) == URIRef(BASE + "W-001")
            and one(graph, n, OWL.assertionProperty) == URIRef(BASE + "hasPart")
            and one(graph, n, OWL.targetIndividual) == URIRef(BASE + "R-01"),
            f"source={one(graph, n, OWL.sourceIndividual)} property={one(graph, n, OWL.assertionProperty)} target={one(graph, n, OWL.targetIndividual)}",
        )
        check(
            "C20 该对象否定断言的三个位置都指向已声明实体",
            all(
                subject_of(graph, RDF.type, kind)
                for kind in (OWL.ObjectProperty, OWL.NamedIndividual)
            ),
        )
    if data_negatives:
        n = data_negatives[0]
        value = one(graph, n, OWL.targetValue)
        check(
            "C21 NegativeDataPropertyAssertion(hasBatchCode, W-002, \"B-1970\")",
            one(graph, n, OWL.sourceIndividual) == URIRef(BASE + "W-002")
            and one(graph, n, OWL.assertionProperty) == URIRef(BASE + "hasBatchCode")
            and isinstance(value, Literal)
            and str(value) == "B-1970",
            f"source={one(graph, n, OWL.sourceIndividual)} property={one(graph, n, OWL.assertionProperty)} value={value!r}",
        )
        check(
            "C22 该数据否定断言的 assertionProperty 已声明为 DatatypeProperty",
            (URIRef(BASE + "hasBatchCode"), RDF.type, OWL.DatatypeProperty) in graph,
        )

    # —— (6) DatatypeDefinition ——
    # OWL 2 RDF 映射（Table 16）：DatatypeDefinition(DT DR) 落成 `DT owl:equivalentClass DR`，
    # 数据范围是 `rdfs:Datatype` + `owl:onDatatype` + `owl:withRestrictions`。
    # 映射表里**没有** `owl:datatypeDefinition` 这个谓词（见 README §2.4 的出处说明）。
    # rdflib 的 OWL 闭合词表里没有这个 term（`OWL.datatypeDefinition` 直接抛 AttributeError），
    # 这本身是第三方对「它不是 OWL 2 词项」的一个佐证；这里用裸 IRI 做同一件事。
    DATATYPE_DEFINITION = URIRef("http://www.w3.org/2002/07/owl#datatypeDefinition")
    check(
        "C23 图中不出现 owl:datatypeDefinition 谓词（OWL 2 RDF 映射无此谓词，rdflib 词表亦无）",
        not list(graph.triples((None, DATATYPE_DEFINITION, None))),
    )
    datatype_head = URIRef(BASE + "WheelDiameter")
    ranges = list(graph.objects(datatype_head, OWL.equivalentClass))
    check("C24 WheelDiameter 有恰一个 owl:equivalentClass 数据范围", len(ranges) == 1, f"count={len(ranges)}")
    if ranges:
        data_range = ranges[0]
        check(
            "C25 数据范围是 rdfs:Datatype 且 onDatatype=xsd:decimal",
            (data_range, RDF.type, RDFS.Datatype) in graph
            and one(graph, data_range, OWL.onDatatype) == XSD.decimal,
            f"onDatatype={one(graph, data_range, OWL.onDatatype)}",
        )
        head = one(graph, data_range, OWL.withRestrictions)
        facets = read_list(graph, head) if head is not None else []
        check(
            "C26 withRestrictions 是 2 个面（Collection）",
            len(facets) == 2 and all(not isinstance(f, Literal) for f in facets),
            f"facets={[str(f) for f in facets]}",
        )
        got = {}
        for facet in facets:
            for predicate, value in graph.predicate_objects(facet):
                if predicate != RDF.type:
                    got[str(predicate)] = str(value)
        check(
            "C27 面恰是 minInclusive=15.0 与 maxInclusive=26.0（decimal）",
            got.get(str(XSD.minInclusive)) == "15.0" and got.get(str(XSD.maxInclusive)) == "26.0",
            f"facets={got}",
        )

    # —— (7) EquivalentDataProperties ——
    check(
        "C28 EquivalentDataProperties(hasBatchCode, hasLotCode)",
        (URIRef(BASE + "hasBatchCode"), OWL.equivalentProperty, URIRef(BASE + "hasLotCode")) in graph,
    )
    check(
        "C29 等价的两端都声明为 DatatypeProperty",
        all(
            (URIRef(BASE + n), RDF.type, OWL.DatatypeProperty) in graph
            for n in ("hasBatchCode", "hasLotCode")
        ),
    )

    # —— (8) DisjointDataProperties ——
    disjoint_nodes = list(graph.subjects(RDF.type, OWL.AllDisjointProperties))
    check("C30 一处 owl:AllDisjointProperties", len(disjoint_nodes) == 1, f"count={len(disjoint_nodes)}")
    if disjoint_nodes:
        head = one(graph, disjoint_nodes[0], OWL.members)
        members = read_list(graph, head) if head is not None else []
        check(
            "C31 owl:members 是 {hasSerialNumber, hasBatchCode} 且两成员都已声明",
            {str(m) for m in members} == {BASE + "hasSerialNumber", BASE + "hasBatchCode"}
            and all((m, RDF.type, OWL.DatatypeProperty) in graph for m in members),
            f"members={[str(m) for m in members]}",
        )
        check(
            "C32 DisjointDataProperties 是**成语**（不写成具体化节点、无 owl:Axiom）",
            not list(graph.subjects(RDF.type, OWL.Axiom)),
        )

    # —— 收尾：8 个结构各命中一次（防「样本写了但没生效」） ——
    hits = {
        "ObjectOneOf": len(one_of_nodes) == 1,
        "ObjectHasSelf": len(self_props) == 1,
        "HasKey": len(keys) == 1,
        "NegativeObjectPropertyAssertion": len(object_negatives) == 1,
        "NegativeDataPropertyAssertion": len(data_negatives) == 1,
        "DatatypeDefinition": bool(ranges),
        "EquivalentDataProperties": (
            URIRef(BASE + "hasBatchCode"), OWL.equivalentProperty, URIRef(BASE + "hasLotCode")
        ) in graph,
        "DisjointDataProperties": len(disjoint_nodes) == 1,
    }
    check(
        "C33 8 个目标结构各命中 1 次（8/8）",
        all(hits.values()) and len(hits) == 8,
        f"missed={[k for k, v in hits.items() if not v]}",
    )

    failed = [c for c in CASES if not c[1]]
    for name, ok, detail in CASES:
        print(f"{'PASS' if ok else 'RED '}  {name}" + (f" —— {detail}" if detail and not ok else ""))
    print(f"\n{len(CASES) - len(failed)}/{len(CASES)} PASS, {len(failed)} RED | triples={len(graph)}")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
