#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""P2（标准互操作与 OWL 2）新增判据的**自证能红**（brief #354）。

与 `run_selftest.sh` 其余组的区别：那些组喂的是**测试替身二进制**，走完整用例；
本脚本直接调 `check.py` 里的断言函数，喂**手写的合规/不合规产物**，只证一件事：

    每一条新判据在「产物合规」时给 ok=True，在「产物有一处不合规」时给 ok=False。

为什么必须单独做这一层：新判据都是读**文件产物**的（JSON-LD / RDF / SQL），
而替身二进制不会产出这些文件；不直接测谓词，就可能出现「谓词恒真」而用例永远绿。

每一组都比**一对**输入（绿的一侧 + 红的一侧）——只证绿会放过恒真谓词，
只证红会把判据天生红当成合格。
"""

import io
import os
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ACC = os.path.dirname(HERE)
REPO = os.path.dirname(os.path.dirname(ACC))
sys.path.insert(0, ACC)
import check  # noqa: E402

fails = 0


class FakeCtx(object):
    """只提供断言真正用到的东西：`expand`（原样返回绝对路径）与 `captures`。"""

    def __init__(self):
        self.captures = {}

    def expand(self, s):
        return s


def run(label, fn, expected, *args, **kw):
    """跑一条断言，比对期望的 ok。"""
    global fails
    ctx = kw.pop("ctx", None) or FakeCtx()
    step, rec = {}, check.Rec([], ACC, 0, kw.pop("stdout", ""), "")
    rec.envelope = kw.pop("envelope", None)
    try:
        ok, detail = fn(ctx, step, rec, *args)
    except check.NotRun as e:
        print("  RED  %s：判据在当前环境不可用（%s）" % (label, e))
        fails += 1
        return
    except Exception as e:  # 判据自己崩了也是不合格
        print("  RED  %s：断言抛异常 %s: %s" % (label, type(e).__name__, e))
        fails += 1
        return
    if ok is expected:
        print("  ok   %s ⇒ ok=%s（%s）" % (label, ok, str(detail)[:110]))
    else:
        print("  RED  %s ⇒ ok=%s（期望 %s）：%s" % (label, ok, expected, str(detail)[:200]))
        fails += 1


def write(dirpath, name, text):
    p = os.path.join(dirpath, name)
    with open(p, "w", encoding="utf-8") as f:
        f.write(text)
    return p


GOOD_JSONLD = """{
  "@context": {"@version": 1.1, "pv": "urn:onto:t:", "prov": "http://www.w3.org/ns/prov#"},
  "@graph": [{"@id": "pv:Device/D1", "@type": "pv:Device", "pv:sn": "SN-1"}]
}
"""

REL_JSONLD = """{
  "@context": {"@version": 1.1, "pv": "urn:onto:t:"},
  "@graph": [{"@id": "Device/D1", "@type": "pv:Device"}]
}
"""

UNDECLARED_JSONLD = """{
  "@context": {"@version": 1.1, "pv": "urn:onto:t:"},
  "@graph": [{"@id": "zz:Device/D1", "@type": "pv:Device"}]
}
"""

OLD_VERSION_JSONLD = """{
  "@context": {"@version": 1.0, "pv": "urn:onto:t:"},
  "@graph": [{"@id": "pv:Device/D1", "@type": "pv:Device"}]
}
"""

TTL_A = """@prefix pv: <urn:onto:t:> .
<urn:onto:t:D1> a pv:Device ; pv:sn "SN-1" .
"""

TTL_A_REORDERED = """@prefix pv: <urn:onto:t:> .
<urn:onto:t:D1> pv:sn "SN-1" ;
    a pv:Device .
"""

TTL_B = """@prefix pv: <urn:onto:t:> .
<urn:onto:t:D1> a pv:Device .
"""

BAD_IRI_TTL = """@prefix pv: <urn:onto:t:> .
<urn:onto:t:rel@pv:D1->pv:D2> a pv:Instance .
"""

SQL_OK = '-- onto SQL DDL 导出（有损清单见 02 §10.4）\nCREATE TABLE "t" ("a" TEXT);\n'
SQL_BAD = '-- 有损清单\nCREATE TABLE "t" (;\n'
SQL_NOLOSS = 'CREATE TABLE "t" ("a" TEXT);\n'

JS_OK = '{"$comment": "有损清单：继承/关系/时间语义有损", "$defs": {}}'

ENV_OK = {"ok": True, "data": {"profile": "EL",
                               "scope_notice": "只判语法片段，不判蕴含：未做 tableau 分类（NG-01）",
                               "violations": []},
          "diagnostics": [], "meta": {"tool": "onto"}}
ENV_REASONING = {"ok": True, "data": {"profile": "EL", "entailed": ["A ⊑ C"]},
                 "diagnostics": [], "meta": {"tool": "onto"}}
ENV_NO_SCOPE = {"ok": True, "data": {"profile": "EL", "scope_notice": "本工具支持推理"},
                "diagnostics": [], "meta": {"tool": "onto"}}
ENV_EMPTY = {"ok": True, "data": {"added": [], "removed": []}, "diagnostics": [], "meta": {}}
ENV_ONE_ADDED = {"ok": True, "data": {"added": ["SubClassOf(<urn:onto:t:A> <urn:onto:t:B>)"],
                                      "removed": []}, "diagnostics": [], "meta": {}}


def main():
    global fails
    tmp = tempfile.mkdtemp(prefix="onto-p2checks.")
    try:
        good = write(tmp, "good.jsonld", GOOD_JSONLD)
        rel = write(tmp, "rel.jsonld", REL_JSONLD)
        undecl = write(tmp, "undecl.jsonld", UNDECLARED_JSONLD)
        old = write(tmp, "old.jsonld", OLD_VERSION_JSONLD)
        ttl_a = write(tmp, "a.ttl", TTL_A)
        ttl_a2 = write(tmp, "a2.ttl", TTL_A_REORDERED)
        ttl_b = write(tmp, "b.ttl", TTL_B)
        bad_iri = write(tmp, "bad-iri.ttl", BAD_IRI_TTL)
        placeholder = write(tmp, "placeholder.ttl",
                            '@prefix pv: <https://onto.example/vocab#> .\n<urn:onto:t:D1> a pv:Device .\n')
        sql_ok = write(tmp, "ok.sql", SQL_OK)
        sql_bad = write(tmp, "bad.sql", SQL_BAD)
        sql_noloss = write(tmp, "noloss.sql", SQL_NOLOSS)
        js_ok = write(tmp, "ok.json", JS_OK)

        print("== AC-22 jsonld_expands_absolute：绝对 IRI ⇒ 绿；相对引用 ⇒ 红")
        run("合规 JSON-LD", check.chk_jsonld_expands_absolute, True, good)
        run("相对 @id（无 scheme）", check.chk_jsonld_expands_absolute, False, rel)
        # JSON-LD 1.1 把「未在 @context 里声明但有 scheme 的紧凑 IRI」（`zz:X`）当作**绝对 IRI**，
        # 处理器不会报错 ⇒ 它不是「相对 IRI」，本判据不给红（给了就是发明严格度）。
        # 「模型前缀是否都在 @context」由下面 `jsonld_context_declares` 单独判。
        run("未声明前缀但形如绝对 IRI ⇒ 仍绿（JSON-LD 1.1 语义）",
            check.chk_jsonld_expands_absolute, True, undecl)

        print("== AC-22 判据 1/4：@version 与前缀声明")
        run("@version 1.1", check.chk_json_at, True, good, "@context.@version", "jeq:1.1")
        run("@version 1.0", check.chk_json_at, False, old, "@context.@version", "jeq:1.1")
        run("前缀 pv 已声明", check.chk_jsonld_context_declares, True, good, "pv,prov")
        run("前缀 om 未声明", check.chk_jsonld_context_declares, False, good, "pv,om")

        print("== AC-23/AC-29 rdf_isomorphic：同图不同序 ⇒ 绿；差一条 ⇒ 红")
        run("同图不同序", check.chk_rdf_isomorphic, True, ttl_a, "turtle", ttl_a2, "turtle")
        run("少一条三元组", check.chk_rdf_isomorphic, False, ttl_a, "turtle", ttl_b, "turtle")

        print("== AC-23 rdf_covers：单向覆盖（声明损失可不入判据，但反向丢件必红）")
        run("子集被覆盖", check.chk_rdf_covers, True, ttl_a, "turtle", ttl_b, "turtle")
        run("子图多出一条", check.chk_rdf_covers, False, ttl_b, "turtle", ttl_a, "turtle")

        print("== AC-23/AC-29 rdf_iris_valid：合法 IRI ⇒ 绿；含 `>` 的关系实例 IRI ⇒ 红")
        run("合法 IRI", check.chk_rdf_iris_valid, True, ttl_a, "turtle")
        run("非法 IRI（含 >）", check.chk_rdf_iris_valid, False, bad_iri, "turtle")

        print("== AC-29 rdf_no_predicates：具体化谓词必须不出现")
        run("无 onto:from/to", check.chk_rdf_no_predicates, True, ttl_a, "turtle",
            "urn:onto:vocab:from,urn:onto:vocab:to")

        print("== AC-23/AC-22 禁用占位域名与有损声明")
        run("无占位域名", check.chk_text_lacks, True, ttl_a, "example.com,example.org,onto.example")
        run("含 onto.example", check.chk_text_lacks, False, placeholder, "example.com,onto.example")
        run("SQL 含『有损』", check.chk_text_has, True, sql_ok, "有损")
        run("JSON Schema 未声明有损", check.chk_text_has, False, sql_noloss, "有损")
        run("JSON Schema 有损清单", check.chk_json_at, True, js_ok, "$comment", "contains:有损")

        print("== AC-23 sql_executes：数据库当裁判")
        run("可执行 DDL", check.chk_sql_executes, True, sql_ok)
        run("语法错 DDL", check.chk_sql_executes, False, sql_bad)

        print("== AC-27 profile 三判据（值 / scope 声明 / 不声称推理）")
        run("profile=EL", check.chk_data_field, True, "profile", "eq:EL", envelope=ENV_OK)
        run("profile 判错", check.chk_data_field, False, "profile", "eq:QL", envelope=ENV_OK)
        run("scope 含两句", check.chk_data_text_has, True, "scope_notice",
            "只判语法,不判蕴含", envelope=ENV_OK)
        run("scope 缺『不判蕴含』", check.chk_data_text_has, False, "scope_notice",
            "只判语法,不判蕴含", envelope=ENV_NO_SCOPE)
        run("信封无推理字段", check.chk_envelope_no_keys, True,
            "entail,infer,consistent,classif", envelope=ENV_OK)
        run("信封出现 entailed", check.chk_envelope_no_keys, False,
            "entail,infer,consistent,classif", envelope=ENV_REASONING)

        print("== AC-32 语义 diff 的桶长度与内容")
        run("added 为空", check.chk_data_field, True, "added", "list_len:0", envelope=ENV_EMPTY)
        run("added 恰 1 条", check.chk_data_field, False, "added", "list_len:0", envelope=ENV_ONE_ADDED)
        run("added 内容对得上", check.chk_data_list_text_has, True, "added",
            "urn:onto:t:A,urn:onto:t:B", envelope=ENV_ONE_ADDED)
        run("added 内容对不上", check.chk_data_list_text_has, False, "added",
            "urn:onto:t:Z", envelope=ENV_ONE_ADDED)

        print("== AC-25 owl_counts_equal：计数逐项比（归零也是不等）")
        ctx = FakeCtx()
        ctx.captures = {"a": {"classes": 3, "axioms": 12}, "b": {"classes": 3, "axioms": 12},
                        "z": {"classes": 3, "axioms": 0}, "n": {"classes": 0, "axioms": 0}}
        run("两侧相同", check.chk_owl_counts_equal, True, "a", "b", "classes,axioms", ctx=ctx)
        run("有一项归零", check.chk_owl_counts_equal, False, "a", "z", "classes,axioms", ctx=ctx)
        run("空对空（全 0）", check.chk_owl_counts_equal, False, "n", "n", "classes,axioms", ctx=ctx)

        print("== AC-31 幂等：changed 必须明确是 false（null/缺键不算）")
        run("changed=false", check.chk_data_field, True, "changed", "bool_false",
            envelope={"ok": True, "data": {"changed": False}, "diagnostics": [], "meta": {}})
        run("changed=true（第二次 add 却改了模型）", check.chk_data_field, False, "changed",
            "bool_false", envelope={"ok": True, "data": {"changed": True}, "diagnostics": [], "meta": {}})
        run("changed 缺键", check.chk_data_field, False, "changed", "bool_false",
            envelope={"ok": True, "data": {}, "diagnostics": [], "meta": {}})

        print("== AC-31 sha_differs：编辑必须真的改变模型（不给空对空留口子）")
        run("两份不同", check.chk_sha_differs, True, ttl_a, ttl_b)
        run("两份相同", check.chk_sha_differs, False, ttl_a, ttl_a)
        # ══════ AC-29b（Protégé 基准：L0 可读 / L1 往返保真 / L2 结构等价）══════
        # 与上面各组同一纪律：每条判据都喂**一对**输入（合规的 + 一处不合规的），
        # 只证绿会放过恒真判据，只证红会把天生红当成合格。
        import json  # 只在下面构造假信封时用（本脚本其余部分不解析 JSON）
        print("== AC-29b L0 可读：PASS / NOT-RUN（明确拒绝）/ FAIL（崩溃·静默丢）三条出路")
        ctx_owl = FakeCtx()
        ctx_owl.spec_codes = check.load_spec_codes()

        def l0_env(counts=None, codes_message=None, code="ONTO-REF-001"):
            if counts is not None:
                return {"ok": True, "data": {"counts": counts}, "diagnostics": [], "meta": {}}
            return {"ok": False,
                    "diagnostics": [{"code": code, "severity": "error", "message": codes_message}],
                    "meta": {}}

        def run_l0(label, expected, exit_code, env, structures="Collection", allow="1"):
            global fails
            rec = check.Rec(["owl", "import"], ACC, exit_code,
                            json.dumps(env), "")
            try:
                ok, detail = check.chk_l0_readable(ctx_owl, {}, rec, structures, allow)
                got = ok
            except check.NotRun as e:
                ok, detail, got = None, str(e), "NOTRUN"
            if got is expected:
                print("  ok   %s ⇒ %s（%s）" % (label, got, str(detail)[:110]))
            else:
                print("  RED  %s ⇒ %s（期望 %s）：%s" % (label, got, expected, str(detail)[:200]))
                fails += 1

        run_l0("读入并解出 17 条公理", True, 0, l0_env(counts={"axioms": 17}))
        run_l0("exit=0 但解出 0 条公理（静默丢）", False, 0, l0_env(counts={"axioms": 0}))
        run_l0("exit=0 但信封没有 counts.axioms", False, 0, l0_env(counts={}))
        run_l0("明确拒绝：REF-001 点名 Collection", "NOTRUN", 1,
               l0_env(codes_message='`rdf:parseType="Collection"` 不在本实现的子集内'))
        run_l0("拒绝但报文没写缺哪种结构", False, 1, l0_env(codes_message="不支持的输入"))
        run_l0("基础样本被拒绝（那是退化）", False, 1,
               l0_env(codes_message='`rdf:parseType="Collection"` 不支持'), allow="0")
        run_l0("报成内部错误", False, 1,
               l0_env(codes_message="Collection 崩了", code="ONTO-INTERNAL-001"))
        run_l0("用法错误（exit=2）不是明确拒绝", False, 2,
               l0_env(codes_message='`rdf:parseType="Collection"` 不支持'))
        run_l0("崩溃（exit=3）", False, 3, l0_env(codes_message="Collection panic"))

        print("== AC-29b L0 点名棘轮：下界不许回退，也不许用「另一种结构」顶替")
        STRUCTS = "Collection,intersectionOf,unionOf,oneOf,hasSelf,hasKey"
        BASE = "Collection,oneOf,hasKey"

        def run_nc(label, expected, exit_code, env=None, structures=STRUCTS,
                   baseline=BASE, stdout=None):
            global fails
            body = stdout if stdout is not None else json.dumps(env)
            rec = check.Rec(["owl", "import"], ACC, exit_code, body, "")
            try:
                ok, detail = check.chk_named_structures_cover(
                    ctx_owl, {}, rec, structures, baseline)
            except Exception as e:
                print("  RED  %s：判据抛异常 %s: %s" % (label, type(e).__name__, e))
                fails += 1
                return
            if ok is expected:
                print("  ok   %s ⇒ ok=%s（%s）" % (label, ok, str(detail)[:110]))
            else:
                print("  RED  %s ⇒ ok=%s（期望 %s）：%s" % (label, ok, expected, str(detail)[:200]))
                fails += 1

        def nc_env(*messages):
            return {"ok": False, "diagnostics": [
                {"code": "ONTO-REF-001", "severity": "error", "message": m} for m in messages],
                "meta": {}}

        run_nc("下界 3 种全部仍被点名", True, 1,
               nc_env("`rdf:parseType=\"Collection\"` 不支持", "owl:oneOf 在类位置不支持",
                      "owl:hasKey 尚未实现"))
        run_nc("下界回退一种（hasKey 不再出现）", False, 1,
               nc_env("`rdf:parseType=\"Collection\"` 不支持", "owl:oneOf 在类位置不支持"))
        run_nc("点名了 structures 里的**另一种**但缺下界（不能顶替）", False, 1,
               nc_env("`rdf:parseType=\"Collection\"` 不支持", "owl:oneOf 在类位置不支持",
                      "owl:hasSelf 尚未实现"))
        run_nc("样本已可读（exit=0）⇒ 闸门空过", True, 0,
               {"ok": True, "data": {"counts": {"axioms": 17}}, "diagnostics": [], "meta": {}})
        run_nc("崩溃（exit=3）不是「点名」", False, 3, nc_env("Collection panic"))
        run_nc("非信封输出（报文不可判）", False, 1, stdout="boom: not an envelope")
        run_nc("baseline 为空（空对空不算闸门）", False, 1,
               nc_env("owl:oneOf 在类位置不支持"), baseline="")
        run_nc("baseline 里混进 structures 之外的名字（闸门与被测对象不一致）", False, 1,
               nc_env("owl:oneOf 在类位置不支持"), baseline="Collection,oneOf,noSuchStructure")
        run_nc("报文只给「不支持」三个字（虽报码但未点名）", False, 1, nc_env("不支持的输入"))

        print("== AC-29b L1 往返保真：丢三元组 / 多出未声明公理都必须红")
        TT = """@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
@prefix : <urn:onto:protege:pv#> .

<urn:onto:protege:pv/ontology> a owl:Ontology .
:Device a owl:Class .
:Station a owl:Class .
:MobileDevice a owl:Class ; rdfs:subClassOf :Device .
:attachedTo a owl:ObjectProperty ; rdfs:domain :Device ; rdfs:range :Station .
:serial a owl:DatatypeProperty ; rdfs:range xsd:string .
:d1 a owl:NamedIndividual, :Device ; :serial "SN-1" ; :attachedTo :s1 .
:s1 a owl:NamedIndividual, :Station .
"""
        f_orig = write(tmp, "a29b-orig.ttl", TT)
        f_lost = write(tmp, "a29b-lost.ttl", TT.replace(
            ":MobileDevice a owl:Class ; rdfs:subClassOf :Device .", ":MobileDevice a owl:Class ."))
        f_extra = write(tmp, "a29b-extra.ttl", TT + ":Station rdfs:subClassOf :Device .\n")
        f_decl = write(tmp, "a29b-decl.ttl", TT + ":Impeller a owl:Class .\n")
        DECL_T = ("http://www.w3.org/2002/07/owl#Class,http://www.w3.org/2002/07/owl#ObjectProperty,"
                  "http://www.w3.org/2002/07/owl#DatatypeProperty,"
                  "http://www.w3.org/2002/07/owl#NamedIndividual")
        run("原样往返（一条不丢）", check.chk_rdf_preserves, True,
            f_orig, "turtle", f_orig, "turtle", DECL_T, "")
        run("丢了一条 SubClassOf", check.chk_rdf_preserves, False,
            f_orig, "turtle", f_lost, "turtle", DECL_T, "")
        run("多出一条未声明的公理", check.chk_rdf_preserves, False,
            f_orig, "turtle", f_extra, "turtle", DECL_T, "")
        run("多出的正是补的 Declaration", check.chk_rdf_preserves, True,
            f_orig, "turtle", f_decl, "turtle", DECL_T, "")

        print("== AC-29b L2 结构等价：本体头 / 四类声明 / 隐式 IRI 补 Declaration")
        ST = TT + """:PumpAssembly a owl:Class ;
    rdfs:subClassOf [ a owl:Restriction ; owl:onProperty :hasPart ; owl:someValuesFrom :Impeller ] .
:hasPart a owl:ObjectProperty .
:Impeller a owl:Class .
"""
        f_st = write(tmp, "a29b-struct.ttl", ST)
        f_nohead = write(tmp, "a29b-nohead.ttl", ST.replace(
            "<urn:onto:protege:pv/ontology> a owl:Ontology .", ""))
        f_nokind = write(tmp, "a29b-nokind.ttl", ST.replace(
            ":serial a owl:DatatypeProperty ; rdfs:range xsd:string .", "")
            .replace(" ; :serial \"SN-1\"", ""))
        f_noprop = write(tmp, "a29b-noprop.ttl", ST.replace(":hasPart a owl:ObjectProperty .", ""))
        f_nofill = write(tmp, "a29b-nofill.ttl", ST.replace(":Impeller a owl:Class .", ""))
        f_noind = write(tmp, "a29b-noind.ttl", ST + ":ghost :attachedTo :s1 .\n")
        FOUR = ("http://www.w3.org/2002/07/owl#Class,http://www.w3.org/2002/07/owl#ObjectProperty,"
                "http://www.w3.org/2002/07/owl#DatatypeProperty,"
                "http://www.w3.org/2002/07/owl#NamedIndividual")
        run("头 + 四类声明 + 隐式 IRI 全已声明", check.chk_owl_structure, True, f_st, "turtle", FOUR)
        run("缺 owl:Ontology 头", check.chk_owl_structure, False, f_nohead, "turtle", FOUR)
        run("缺某一类声明（DatatypeProperty）", check.chk_owl_structure, False, f_nokind, "turtle", FOUR)
        run("restriction 的 onProperty 未声明", check.chk_owl_structure, False, f_noprop, "turtle", FOUR)
        run("restriction 的填充类未声明", check.chk_owl_structure, False, f_nofill, "turtle", FOUR)
        run("断言主语未声明个体", check.chk_owl_structure, False, f_noind, "turtle", FOUR)

        print("== AC-29b L2 restriction 逐条对上 OWL 2 RDF 映射（含条数一致）")
        f_r2 = write(tmp, "a29b-r2.ttl", ST + """:Other a owl:Class ;
    rdfs:subClassOf [ a owl:Restriction ; owl:onProperty :hasPart ; owl:allValuesFrom :Impeller ] .
""")
        f_twoqual = write(tmp, "a29b-twoqual.ttl", ST.replace(
            "owl:someValuesFrom :Impeller", "owl:someValuesFrom :Impeller ; owl:allValuesFrom :Impeller"))
        f_noonprop = write(tmp, "a29b-noonprop.ttl", ST.replace(
            "a owl:Restriction ; owl:onProperty :hasPart ; owl:someValuesFrom :Impeller",
            "a owl:Restriction ; owl:someValuesFrom :Impeller"))
        run("restriction 逐条合法且条数一致", check.chk_owl_restrictions, True,
            f_st, "turtle", f_st, "turtle", "1")
        run("一个 restriction 有两个限定符", check.chk_owl_restrictions, False,
            f_twoqual, "turtle", f_st, "turtle", "1")
        run("restriction 缺 onProperty", check.chk_owl_restrictions, False,
            f_noonprop, "turtle", f_st, "turtle", "1")
        run("条数与原文件不一致（原 2 / 产物 1）", check.chk_owl_restrictions, False,
            f_st, "turtle", f_r2, "turtle", "1")
        run("原文件没有 restriction 但规格要求 >=1", check.chk_owl_restrictions, False,
            f_orig, "turtle", f_orig, "turtle", "1")

        print("== AC-29b 边界：L3 语义（推理）/ L4 GUI 必须显式不承诺")
        WHY = "NG-01 不做推理 / NG-04 headless"
        ctx_scope = FakeCtx()
        ctx_scope.case_mod = type("M", (), {
            "NOT_PROMISED": ["L3 语义（推理）", "L4 GUI"], "NOT_PROMISED_REASON": WHY})
        ctx_bad = FakeCtx()
        ctx_bad.case_mod = type("M", (), {
            "NOT_PROMISED": ["L3 语义（推理）"], "NOT_PROMISED_REASON": WHY})
        ctx_none = FakeCtx()
        ctx_nowhy = FakeCtx()
        ctx_nowhy.case_mod = type("M", (), {"NOT_PROMISED": ["L3 语义（推理）", "L4 GUI"]})
        ctx_blankwhy = FakeCtx()
        ctx_blankwhy.case_mod = type("M", (), {
            "NOT_PROMISED": ["L3 语义（推理）", "L4 GUI"], "NOT_PROMISED_REASON": "   "})
        run("两个边界都声明", check.chk_not_promised, True, "L3 语义（推理）|L4 GUI", ctx=ctx_scope)
        run("漏了 L4 GUI", check.chk_not_promised, False, "L3 语义（推理）|L4 GUI", ctx=ctx_bad)
        run("完全没有 NOT_PROMISED", check.chk_not_promised, False, "L3 语义（推理）|L4 GUI", ctx=ctx_none)
        run("声明了边界但没写理由（NOT_PROMISED_REASON 缺）", check.chk_not_promised, False,
            "L3 语义（推理）|L4 GUI", ctx=ctx_nowhy)
        run("理由只有空白（空对空不算理由）", check.chk_not_promised, False,
            "L3 语义（推理）|L4 GUI", ctx=ctx_blankwhy)

        # ══════ AC-29c OWL 语义层互等（裁判 = ROBOT 1.9.11 / OWL API 4.5.29）══════
        # 这一层测的是「判据会不会读**裁定语**」：用**测试替身 java**（fake-robot-java.py）演
        # ROBOT 会说的那几句话。它**不**测「我们的导出让 OWL API 满意」—— 那只有真 ROBOT 能说
        # （见 check.py 的生产跑法）。替身在 detail 里自曝身分（`java=env ONTO_ACCEPTANCE_JAVA`）。
        print("== AC-29c 语义层互等：裁定语是唯一凭据（退出码 / 子串 / 空输出 / 裁判失败都必须红）")
        fx = os.path.join(tmp, "protege")
        os.makedirs(fx, exist_ok=True)
        for _n in ("basic.owl", "collections.owl", "annotations.owl"):
            with open(os.path.join(REPO, "tests", "fixtures", "protege", _n), "rb") as _f:
                _blob = _f.read()
            with open(os.path.join(fx, _n), "wb") as _f:
                _f.write(_blob)
        with open(os.path.join(fx, "stub-product.rdf"), "wb") as _f:
            _f.write(b"stub format rdfxml\n")
        fake_java = os.path.join(HERE, "fake-robot-java.py")
        os.chmod(fake_java, 0o755)
        stub_jar = os.path.join(tmp, "robot.jar")
        with open(stub_jar, "wb") as _f:
            _f.write(b"stub jar")
        ident_rep = write(tmp, "report-identical-plus-diff.txt",
                          "Ontologies are identical\n\n"
                          "+ Declaration(Class(<urn:x#Y>))\n")
        empty_rep = write(tmp, "report-empty.txt", "")
        FIXED = {"ONTO_ACCEPTANCE_JAVA": fake_java, "ONTO_ACCEPTANCE_ROBOT_JAR": stub_jar}

        def judge_ctx():
            c = FakeCtx()
            c.work = fx
            return c

        def judge_run(label, fn, expected, *args, **env):
            """跑一条「裁判类」断言，并把 `MissingJudge` 当一种**期望**（NOT-RUN 不是红）。"""
            global fails
            keys = ("ONTO_ACCEPTANCE_JAVA", "ONTO_ACCEPTANCE_ROBOT_JAR",
                    "ONTO_STUB_ROBOT_FORCE_DIFF", "ONTO_STUB_ROBOT_EXIT",
                    "ONTO_STUB_ROBOT_REPORT_FILE", "ONTO_STUB_ROBOT_CONVERT_FROM",
                    "ONTO_STUB_ROBOT_STDERR")
            saved = dict((k, os.environ.get(k)) for k in keys)
            for k in keys:
                os.environ.pop(k, None)
            os.environ.update(env)
            try:
                try:
                    ok, detail = fn(judge_ctx(), {}, check.Rec([], ACC, 0, "", ""), *args)
                except check.MissingJudge as e:
                    ok, detail = "notrun", str(e)
                except Exception as e:            # 判据自己崩了也是不合格
                    ok, detail = "crash", "%s: %s" % (type(e).__name__, e)
            finally:
                for k, v in saved.items():
                    if v is None:
                        os.environ.pop(k, None)
                    else:
                        os.environ[k] = v
            if ok == expected:
                print("  ok   %s ⇒ %s（%s）" % (label, ok, str(detail)[:120]))
            else:
                print("  RED  %s ⇒ %s（期望 %s）：%s" % (label, ok, expected, str(detail)[:220]))
                fails += 1

        L, R = os.path.join(fx, "basic.owl"), os.path.join(fx, "stub-product.rdf")
        OTH = os.path.join(fx, "collections.owl")
        ANN = os.path.join(fx, "annotations.owl")
        # 「我们自己的另一份产物」（与上两者都不同、也不以 `stub ` 开头）：测校准分支的第三条
        with open(os.path.join(fx, "third.rdf"), "wb") as _f:
            _f.write("onto rdfxml output (third path)".encode("utf-8"))
        THIRD = os.path.join(fx, "third.rdf")
        judge_run("裁定 = Ontologies are identical", check.chk_robot_diff_identical, True,
                  L, R, "", "rdfxml", **FIXED)
        judge_run("两份不同（2 条 Declaration）", check.chk_robot_diff_identical, False,
                  L, OTH, "", "rdfxml", **FIXED)
        judge_run("报文以 identical 开头但另附差异（子串匹配必须红）",
                  check.chk_robot_diff_identical, False, L, R, "", "rdfxml",
                  ONTO_STUB_ROBOT_REPORT_FILE=ident_rep, **FIXED)
        judge_run("零输出（空对空不算 identical）", check.chk_robot_diff_identical, False,
                  L, R, "", "rdfxml", ONTO_STUB_ROBOT_REPORT_FILE=empty_rep, **FIXED)
        judge_run("裁判自己 exit=1（失败不是一致）", check.chk_robot_diff_identical, False,
                  L, R, "", "rdfxml", ONTO_STUB_ROBOT_EXIT="1", **FIXED)
        judge_run("缺 robot.jar ⇒ NOT-RUN（不折算 PASS）", check.chk_robot_diff_identical,
                  "notrun", L, R, "", "rdfxml",
                  ONTO_ACCEPTANCE_JAVA=fake_java,
                  ONTO_ACCEPTANCE_ROBOT_JAR=os.path.join(tmp, "no-such-robot.jar"))
        judge_run("缺 java ⇒ NOT-RUN 且点名 java", check.chk_robot_diff_identical,
                  "notrun", L, R, "", "rdfxml",
                  ONTO_ACCEPTANCE_JAVA=os.path.join(tmp, "no-such-java"),
                  ONTO_ACCEPTANCE_ROBOT_JAR=stub_jar)
        judge_run("自证：已知不同的一对 ⇒ 报出差异公理", check.chk_robot_diff_detects_difference,
                  True, L, OTH, "", "rdfxml", **FIXED)
        judge_run("自证：喂同一份文件 ⇒ 必须红（否则核心判据是恒真谓词）",
                  check.chk_robot_diff_detects_difference, False, L, L, "", "rdfxml", **FIXED)
        judge_run("样本 import 了没登记的 IRI ⇒ 红并点名", check.chk_robot_diff_identical, False,
                  ANN, R, "", "rdfxml", **FIXED)
        judge_run("导入表指向的样本不在 work/ ⇒ 红（不让裁判去联网）",
                  check.chk_robot_diff_identical, False, ANN, R,
                  "http://www.semanticweb.org/onto/ontologies/2024/1/protege-basic=ghost.owl",
                  "rdfxml", **FIXED)
        # 基准校准分支（三条条件）：校准不能用成「什么都放过」。
        judge_run("裁判自己往返是 identical ⇒ 差异在我们这侧，校准不许洗白",
                  check.chk_robot_diff_identical, False, L, OTH, "", "rdfxml", **FIXED)
        judge_run("原文件写不回去，但产物 ≡ 裁判往返 ⇒ 绿（目标校准，并自曝）",
                  check.chk_robot_diff_identical, True, L, OTH, "", "rdfxml",
                  ONTO_STUB_ROBOT_CONVERT_FROM=OTH, **FIXED)
        judge_run("原文件写不回去，产物也与裁判往返不等 ⇒ 红（差异在我们这侧）",
                  check.chk_robot_diff_identical, False, L, THIRD, "", "rdfxml",
                  ONTO_STUB_ROBOT_CONVERT_FROM=OTH, **FIXED)

        print("== AC-30 格式面（能力面同源）：文档 == CLI == MCP 三处相等，任一不等必红并列差集")
        prop, doc = check.load_owl_format_spec()
        fmt_tools = check.load_owl_format_tools()
        if len(fmt_tools) < 2:
            print("  RED  03 §五 只解出带 `%s` 的工具 %s：入口间一致性无从判定" % (prop, fmt_tools))
            fails += 1
        one = doc[0]

        def cli_probe(accepted):
            """模拟 `probe_formats` 的观测记录（与 _probe_formats 同形）。"""
            rows = []
            for f in list(doc) + ["no-such-format"]:
                ok = f in accepted
                rows.append({"format": f, "documented": f in doc, "exit": 0 if ok else 2,
                             "note": "" if ok else "未知 --format：%s" % " | ".join(doc)})
            return {"format_prop": prop, "documented": list(doc), "accepted": list(accepted),
                    "unknown_accepted": [r["format"] for r in rows
                                         if not r["documented"] and r["exit"] == 0],
                    "results": rows}

        def mcp_enums(export, imp=None):
            imp = list(export) if imp is None else imp
            out = {}
            for t in fmt_tools:
                out[t] = {prop: list(export if t == fmt_tools[0] else imp)}
            return out

        def fmt_calls(failing=(), unknown_ok=False, unknown_code="ONTO-MCP-001",
                      unknown_lists=True):
            """模拟 `format_calls` 的观测记录（与 mcp_session 同形）。

            `failing` = 声明了却导不出的格式（声明≠凭据的那一类）。
            """
            rows = []
            for f in doc:
                rows.append({"format": f, "documented": True, "ok": f not in failing,
                             "error_code": None, "diag_codes": [],
                             "note": "" if f not in failing else "导出失败：不支持该格式"})
            rows.append({"format": "no-such-format", "documented": False,
                         "ok": unknown_ok,
                         "error_code": None if not unknown_code else unknown_code,
                         "diag_codes": [unknown_code] if unknown_code else [],
                         "note": ("可用格式: " + " / ".join(doc)) if unknown_lists else "不支持"})
            return rows

        def parity_ctx(accepted, enums, calls=None):
            c = FakeCtx()
            c.captures = {"cli_fmts": cli_probe(accepted), "mcp_enums": enums,
                          "mcp_calls": fmt_calls() if calls is None else calls}
            return c

        run("三处相等（含逐格式真导出）", check.chk_format_parity, True,
            "cli_fmts", "mcp_enums", "mcp_calls", ctx=parity_ctx(doc, mcp_enums(doc)))
        run("从 MCP 集合里删一个格式（brief #422 的负例）", check.chk_format_parity, False,
            "cli_fmts", "mcp_enums", "mcp_calls",
            ctx=parity_ctx(doc, mcp_enums([f for f in doc if f != one])))
        run("MCP 两个入口之间分叉", check.chk_format_parity, False,
            "cli_fmts", "mcp_enums", "mcp_calls",
            ctx=parity_ctx(doc, mcp_enums(doc, [f for f in doc if f != one])))
        run("MCP 的 format 枚举整个不存在（机读面缺失）", check.chk_format_parity, False,
            "cli_fmts", "mcp_enums", "mcp_calls", ctx=parity_ctx(doc, {}))
        run("CLI 不认文档里有的一个格式", check.chk_format_parity, False,
            "cli_fmts", "mcp_enums", "mcp_calls",
            ctx=parity_ctx([f for f in doc if f != one], mcp_enums(doc)))
        run("MCP 多一个规格里没有的格式", check.chk_format_parity, False,
            "cli_fmts", "mcp_enums", "mcp_calls",
            ctx=parity_ctx(doc, mcp_enums(list(doc) + ["nonsense"])))
        run("MCP 声明了却导不出（声明≠凭据）", check.chk_format_parity, False,
            "cli_fmts", "mcp_enums", "mcp_calls",
            ctx=parity_ctx(doc, mcp_enums(doc), fmt_calls(failing=(one,))))
        run("MCP 接受了规格里没有的格式", check.chk_format_parity, False,
            "cli_fmts", "mcp_enums", "mcp_calls",
            ctx=parity_ctx(doc, mcp_enums(doc), fmt_calls(unknown_ok=True)))
        run("MCP 拒绝未知格式但不报码（R3）", check.chk_format_parity, False,
            "cli_fmts", "mcp_enums", "mcp_calls",
            ctx=parity_ctx(doc, mcp_enums(doc), fmt_calls(unknown_code=None)))
        run("MCP 拒绝未知格式但报文不列可用项（R3）", check.chk_format_parity, False,
            "cli_fmts", "mcp_enums", "mcp_calls",
            ctx=parity_ctx(doc, mcp_enums(doc), fmt_calls(unknown_lists=False)))

        print("== AC-30 负探针：文档里没有的格式必须被拒且报文列出可用项")
        def probe_of(unknown_accepted, silent=False):
            rows = [{"format": f, "documented": True, "exit": 0, "note": ""} for f in doc]
            rows.append({"format": "no-such-format", "documented": False,
                         "exit": 0 if unknown_accepted else 2,
                         "note": "" if silent else "未知 --format：%s" % " | ".join(doc)})
            return {"documented": list(doc), "unknown_accepted":
                    ["no-such-format"] if unknown_accepted else [], "results": rows}

        run("负探针被拒且列出可用项", check.chk_format_probe_rejects_unknown, True,
            envelope={"ok": True, "data": probe_of(False), "diagnostics": []})
        run("负探针竟然被接受（「什么都认」）", check.chk_format_probe_rejects_unknown, False,
            envelope={"ok": True, "data": probe_of(True), "diagnostics": []})
        run("被拒了但报文不列可用项（用户不知道能写什么）",
            check.chk_format_probe_rejects_unknown, False,
            envelope={"ok": True, "data": probe_of(False, silent=True), "diagnostics": []})
        run("根本没跑负探针（「都认」与「按规格认」分不开）",
            check.chk_format_probe_rejects_unknown, False,
            envelope={"ok": True, "data": {"documented": list(doc),
                                           "unknown_accepted": [], "results": []},
                      "diagnostics": []})

        # ── AC-18 适配器契约（brief #437）：入口面 + 语义面各一组绿/红 ──
        print("== AC-18 适配器：入口面（规格取值全认 / 规格外必拒且列出可用值）")
        af, av, _where = check.load_adapter_spec()
        base_sha = "a" * 64

        def arun(label, exit_code, sha, triples, documented=True, msg=""):
            return {"adapter": label, "documented": documented, "exit": exit_code,
                    "sha": sha, "bytes": 236, "triples": triples,
                    "envelope": (None if exit_code == 2 else True),
                    "message": msg, "timed_out": False}

        TRIPLES = [["ONTO-REF-001", "error", "pv:Station/ST1"]]

        def probe_ap(doc_exit=0, unknown_exit=2, unknown_msg=None, stub_sha=None,
                     stub_triples=None, missing_default=False, base=base_sha):
            msg = ("onto: 未知 %s \u0060%s\u0060（可用值: %s）"
                   % (af, "no-such-adapter", " / ".join(av)))
            runs = [] if missing_default else [arun("(默认)", 0, base, TRIPLES)]
            for i, v in enumerate(av):
                runs.append(arun(v, doc_exit, stub_sha if (i and stub_sha) else base,
                                 stub_triples if (i and stub_triples) else TRIPLES))
            runs.append(arun("no-such-adapter", unknown_exit, None, [], documented=False,
                             msg=(unknown_msg if unknown_msg is not None else msg)))
            return {"flag": af, "documented": list(av), "declared_in": {"05": list(av)},
                    "unknown": "no-such-adapter",
                    "baseline": {"path": "/tmp/builtin.jsonld", "sha": base, "bytes": 236},
                    "results": runs}

        def actx(probe):
            c = FakeCtx()
            c.captures["adapter_probe"] = probe
            return c

        run("两条路径同语义（规格取值全认、规格外被拒且列可用值）",
            check.chk_adapter_surface, True, "adapter_probe", ctx=actx(probe_ap()))
        run("规格里的适配器不被认（exit=2）", check.chk_adapter_surface, False, "adapter_probe",
            ctx=actx(probe_ap(doc_exit=2)))
        run("接受了规格外的适配器名（取值域不受约束）",
            check.chk_adapter_surface, False, "adapter_probe",
            ctx=actx(probe_ap(unknown_exit=0, unknown_msg="ok")))
        run("拒绝规格外名字但不是用法错（exit=1，语义不符 03 §2.3）",
            check.chk_adapter_surface, False, "adapter_probe", ctx=actx(probe_ap(unknown_exit=1)))
        run("拒绝了但报文不列可用值（R3）", check.chk_adapter_surface, False, "adapter_probe",
            ctx=actx(probe_ap(unknown_msg="onto: 无效参数")))

        print("== AC-18 适配器：语义面（产物逐字节相同 + 诊断三元组相同）")
        run("两条载入路径产物与诊断都相同", check.chk_adapter_identity, True, "adapter_probe",
            ctx=actx(probe_ap()))
        run("stub 路径产物字节不同（逐字节比对必须红）",
            check.chk_adapter_identity, False, "adapter_probe",
            ctx=actx(probe_ap(stub_sha="b" * 64)))
        run("stub 路径多一条诊断（适配器改了语义）",
            check.chk_adapter_identity, False, "adapter_probe",
            ctx=actx(probe_ap(stub_triples=TRIPLES + [["ONTO-REF-001", "error", "pv:X"]])))
        run("没有 S1 的基准件（无从比对，不是通过）",
            check.chk_adapter_identity, False, "adapter_probe", ctx=actx(probe_ap(base=None)))
        run("没有默认运行（基准侧不可判定）",
            check.chk_adapter_identity, False, "adapter_probe",
            ctx=actx(probe_ap(missing_default=True)))

        # ── AC-18 规格漂移（brief #442 / selftest ㊴e）：取值域跟着**受控规格**走 ──
        # 这一层证两件事，缺一就是假绿：
        #   ① 期望集是**解析出来的**（受控规格换个取值域，判据跟着换）—— 写死 stub 的实现会红；
        #   ② 矛盾**仍被拒**（两处受控规格互相打架 ⇒ SystemExit）—— 别把「漂移」做成「放宽」。
        print("== AC-18 规格漂移：期望集从（受控）规格反解，矛盾仍被拒")
        doc03 = io.open(check._SPEC_DOC_DEFAULT["03"], encoding="utf-8").read()
        doc05 = io.open(check._SPEC_DOC_DEFAULT["05"], encoding="utf-8").read()
        DECL = "--adapter <file\\|stub>"

        def spec_file(name, text):
            return write(tmp, name, text)

        only_file = spec_file("05-file-only.md", doc05.replace(DECL, "--adapter <file>"))
        with_drift = spec_file("05-drifted.md", doc05.replace(DECL, "--adapter <file\\|drift>"))
        no_decl = spec_file("05-no-decl.md", doc05.replace(DECL, "--adapter-x"))
        doc03_wide = spec_file("03-wide.md", doc03.replace(DECL, "--adapter <file\\|stub\\|other>"))

        def spec_case(label, envs, expect, want_detail=()):
            """expect：`"refuse"` 或取值域列表。`want_detail` 是要在展示项里出现的串。"""
            saved = dict((k, os.environ.get(k)) for k in envs)
            for k, v in envs.items():
                os.environ[k] = v
            try:
                try:
                    flag, vals, declared = check.load_adapter_spec()
                    got, detail = list(vals), "%s=%s ｜ %s" % (
                        flag, check._fmt_set(vals),
                        " ｜ ".join("%s=%s" % (k, check._fmt_set(v) if v else "未列出")
                                    for k, v in declared.items()))
                except SystemExit as e:
                    got, detail = "refuse", str(e)
            finally:
                for k, v in saved.items():
                    if v is None:
                        os.environ.pop(k, None)
                    else:
                        os.environ[k] = v
            if expect == "refuse":
                ok = got == "refuse"
            else:
                ok = (got == expect and all(w in detail for w in want_detail))
            if ok:
                print("  ok   %s ⇒ %s" % (label, str(detail)[:130]))
            else:
                print("  RED  %s ⇒ %s（期望 %s%s）" % (
                    label, str(detail)[:160], expect,
                    "" if not want_detail else " 且含 %s" % list(want_detail)))
                fails += 1

        spec_case("生产跑法（无受控覆盖）：取值域 = 文档声明", {}, ["file", "stub"],
                  ("文档05={file,stub}", "文档03={file,stub}"))
        spec_case("受控 05 只剩 file（03 未同步）⇒ 取值域跟受控规格走",
                  {"ONTO_ACCEPTANCE_SPEC_05": only_file}, ["file"],
                  ("文档05={file}", "文档03={file,stub}"))
        spec_case("受控 05 多一个漂移值 ⇒ 取值域跟着变（不是写死 stub）",
                  {"ONTO_ACCEPTANCE_SPEC_05": with_drift}, ["drift", "file"],
                  ("文档05={drift,file}",))
        spec_case("受控 05 里没有声明 ⇒ 回落到 03（不硬错、也不发明取值）",
                  {"ONTO_ACCEPTANCE_SPEC_05": no_decl}, ["file", "stub"])
        spec_case("两处受控规格互相矛盾 ⇒ 拒绝判人（漂移不是放宽）",
                  {"ONTO_ACCEPTANCE_SPEC_05": only_file,
                   "ONTO_ACCEPTANCE_SPEC_03": doc03_wide}, "refuse")
        spec_case("受控 05 读不到 ⇒ 硬错（受控规格路径不成立）",
                  {"ONTO_ACCEPTANCE_SPEC_05": os.path.join(tmp, "no-such-spec.md")}, "refuse")

    finally:
        import shutil
        shutil.rmtree(tmp, ignore_errors=True)
    if fails:
        print("P2 判据自证 FAIL：%d 项 —— 新判据不可信，不得上岗。" % fails)
        return 1
    print("P2 判据自证 OK（含 AC-29b 的 L0/L1/L2 与 AC-18 适配器的入口面/语义面）："\
          "每条新判据都在合规产物上给绿、在**一处**不合规时给红。")
    return 0


if __name__ == "__main__":
    sys.exit(main())
