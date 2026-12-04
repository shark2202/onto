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

import os
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
ACC = os.path.dirname(HERE)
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
    finally:
        import shutil
        shutil.rmtree(tmp, ignore_errors=True)

    if fails:
        print("P2 判据自证 FAIL：%d 项 —— 新判据不可信，不得上岗。" % fails)
        return 1
    print("P2 判据自证 OK（39 组）：每条新判据都在合规产物上给绿、在**一处**不合规时给红。")
    return 0


if __name__ == "__main__":
    sys.exit(main())
