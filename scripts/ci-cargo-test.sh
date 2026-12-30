#!/usr/bin/env bash
# cargo test + 把结论写进 check-run 注解。
#
# 为什么要这一手：Actions 的日志下载接口（…/logs）要仓库管理员权限，而发布用的 token
# 没有，v0.7.5.5 连续两轮 build-linux 在 "Run Rust tests" 退 101，Windows 两轮全绿，
# 我却只能看到 "Process completed with exit code 101" 一句话，猜不出来是哪条用例。
# 注解走 check-runs/<jobId>/annotations，只读权限就能拿，所以把失败的用例名、
# 编译错误和结果行塞成 ::error:: 行。
set -u
log=$(mktemp)
cargo test --manifest-path src-tauri/Cargo.toml --no-fail-fast >"$log" 2>&1
rc=$?

if [ "$rc" -eq 0 ]; then
  # 绿的时候什么都不写：这些行是 ::error::，写出去就会挂在 Checks 页上。
  grep -E '^test result:' "$log" | tail -3
  exit 0
fi

# 编译期失败（cargo 自己的 error，不是用例断言）
grep -E '^error(\[E[0-9]+\]|:)' "$log" | grep -vE 'test failed, to rerun|target failed' \
  | head -8 | sed 's/^/::error::cargo: /'
# 断言失败的用例名：cargo 在 "failures:" 之后单独列出这些 4 空格缩进的名字
awk '/^failures:$/{f=1; next}
     f && /^[[:space:]]+[A-Za-z0-9_]+(::[A-Za-z0-9_]+)+$/ {print "::error::FAILED " $1; n++; if (n>=20) exit}
     f && /^test result:/ {f=0}' "$log"
grep -E '^test result:' "$log" | sed 's/^/::error::result: /'
# 每条失败用例的 panic 首行，定位最快
grep -E "^---- .* stdout ----$" -A3 "$log" | grep -E "panicked at|assertion|left:|right:" | head -12 | sed 's/^/::error::why: /'

if [ "$rc" -ne 0 ] && [ ! -s "$log" ]; then
  echo "::error::cargo test 没有任何输出，可能是进程被杀"
fi
exit "$rc"
