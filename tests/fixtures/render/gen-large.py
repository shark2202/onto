#!/usr/bin/env python3
"""生成 render/large-2001.onto —— AC-09/AC-17 的 ONTO-LIMIT-001 边界样本。

确定性：固定行数与固定编号，不读时钟/随机数/环境变量；两次运行字节相同。
边界口径：onto-render 的默认上限是 MAX_NODES=2000（02 §11.3），
本文件给 2001 个实体，instance 视图的节点数 = 2001 > 2000 ⇒ 必须**拒绝渲染**
并返回 ONTO-LIMIT-001（不是截断，见 @render 的 handoff）。

重新生成：python3 tests/fixtures/render/gen-large.py > tests/fixtures/render/large-2001.onto
"""
COUNT = 2001

HEADER = """// AC-09/AC-17 规模边界样本：2001 个实体，超过 onto-render 的 2000 节点上限。
// 期望：instance 视图返回 ONTO-LIMIT-001 并拒绝渲染（不截断）；schema 视图仍可渲染。
// 本文件由 tests/fixtures/render/gen-large.py 生成（确定性，勿手改）。
// 为大样本例外：行数远超 40 行上限（brief #214 允许，已注明）。
namespace big

type Node {
  id: string! @key
  name: string!
}
"""

def main() -> None:
    out = [HEADER]
    for i in range(1, COUNT + 1):
        out.append(
            'entity N%04d: Node { id = "N-%04d" name = "node %04d" }\n' % (i, i, i)
        )
    print("".join(out), end="")

if __name__ == "__main__":
    main()
