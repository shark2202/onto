#!/usr/bin/env python3
"""生成确定性基准模型（04 §9.2 / AC-14）。

同参数两次运行输出逐字节相同：无时间戳、无随机数、无绝对路径。
用法:
  gen-bench.py --stations 4000 --devices 5000 --alarms 1000 --alarms-per-device 9 > m.onto
节点数 = stations + devices + alarms；边数 = devices(located_at) + devices*alarms_per_device(raises)。
默认 10000 节点 / 50000 边。
"""
import argparse

ap = argparse.ArgumentParser()
ap.add_argument("--stations", type=int, default=4000)
ap.add_argument("--devices", type=int, default=5000)
ap.add_argument("--alarms", type=int, default=1000)
ap.add_argument("--alarms-per-device", type=int, default=9)
a = ap.parse_args()

w = []
w.append("// 基准模型（scripts/gen-bench.py 生成，勿手改）")
w.append("namespace bench")
w.append("")
w.append("enum DeviceKind { INVERTER, METER, WEATHER }")
w.append("")
w.append("type Station {")
w.append("  code: string! @key")
w.append("  name: string!")
w.append("  province: string?")
w.append("}")
w.append("")
w.append("type Device {")
w.append("  sn: string! @key")
w.append("  kind: DeviceKind!")
w.append("  station: Station!")
w.append("  capacity: decimal? @unit(\"kW\")")
w.append("  alarms: [Alarm]?")
w.append("}")
w.append("")
w.append("type Alarm {")
w.append("  code: string! @key")
w.append("  level: int!")
w.append("  message: string?")
w.append("}")
w.append("")
w.append("relation located_at: Device -> Station { src: 1..1, dst: 0..* }")
w.append("relation raises: Device -> Alarm { src: 0..*, dst: 0..* }")
w.append("")
w.append("constraint station_required on Device { require station }")
w.append("constraint unique_sn on Device { unique sn }")
w.append("constraint no_located_cycle on Device { acyclic located_at }")
w.append("")
for i in range(a.stations):
    w.append('entity S%d: Station { code = "ST-%06d" name = "站点 %06d" province = "福建" }' % (i, i, i))
w.append("")
for i in range(a.alarms):
    w.append('entity A%d: Alarm { code = "AL-%06d" level = %d message = "告警 %06d" }' % (i, i, i % 4, i))
w.append("")
n = a.alarms_per_device if a.alarms else 0
for i in range(a.devices):
    refs = ", ".join("A%d" % ((i * n + k) % a.alarms) for k in range(n)) if n else ""
    w.append('entity D%d: Device { sn = "INV-%06d" kind = INVERTER station = S%d capacity = %d.0 alarms = [%s] }'
             % (i, i, i % a.stations, (i % 90) + 1, refs))
print("\n".join(w))
