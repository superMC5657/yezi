# Issue 33：真实回环重放

普通 crate 单测不依赖本夹具，不增加 ignored。这个额外验收复用真正的
resolve_app_detail、get_trend_board(Daily) 和 HTTP 执行器；不会访问公网、
安装系统 CA、改网络代理或改生产 TLS。flight_fixture.py 建临时 CA 和私有回环监听；
测试专用池只在 test-support 下把原 HTTPS 主机解析到回环，用正常证书和主机校验。
通知与请求录制只含合成标签，无用户数据。需 Python 3.11+ 和 OpenSSL。

从含本证据的仓库根执行（candidate 用实际签入本票的提交，不能拿未改树冒充）：

~~~bash
root=$PWD
driver="$root/.scratch/049-core-and-dual-shell-optimization/specs/10-http-requests/evidence/33"
variant=candidate                     # baseline 则用 30285a8028b41a62e50a69d88fe42f0ae59413f8
rev=HEAD
work=$(mktemp -d)
mkdir "$work/source"
git archive "$rev" | tar -x -C "$work/source"
if [ "$variant" = candidate ]; then
  python3 "$driver/overlay-test-only.py" "$work/source" --negatives
else
  python3 "$driver/overlay-test-only.py" "$work/source"
fi
(
  cd "$work/source"
  CARGO_TARGET_DIR="$work/build" cargo test --locked -p yezi-catalog --lib --no-run \
    --message-format=json >"$work/build.jsonl"
)
binary=$(python3 - "$work/build.jsonl" <<'PY'
import json, sys
rows = [r for r in map(json.loads, open(sys.argv[1])) if r.get("reason") == "compiler-artifact"
        and r["target"]["name"] == "yezi_catalog" and r.get("executable")]
assert len(rows) == 1 and not rows[0]["fresh"]
print(rows[0]["executable"])
PY
)
python3 "$driver/run-capture.py" "$binary" "$variant" "$work/receipts"
~~~

每个响应门在实际收到请求后才打开。详情先记录独立冷请求的路径计数，再启动已
前进到 Pending 的五路调用。Daily 走真实生产 HTTPS URL（为此 fixture 单独解析到
可信的回环），每次五路全返回同一成功榜单。基线模式要求重现重复，不是对原版
宣称通过合并验收。候选另有实际取消与权限负例。receipts 保留每次 ELF SHA、
服务端请求明细、测试 stdout 和退出码。
