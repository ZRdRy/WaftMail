#!/usr/bin/env bash
# 在这台 Mac 上试用原生客户端（native/，GPUI）：构建 release 版，在单独的预览文件夹里打开它，
# 里面只有虚构的示例邮箱。说明见 docs/native-rewrite/07-try-native.md。
#
#   native/scripts/try-native.sh            构建并打开（第一次打开时放入示例邮件）
#   native/scripts/try-native.sh --fresh    清空预览文件夹，重新放入示例邮件后打开
#   native/scripts/try-native.sh --remove   删除预览文件夹，不打开
#
# 不碰正式版 WaftMail：
# - 数据只在预览文件夹里（路径里没有 app.waftmail；app 自己也拒绝这样的数据目录）。
# - 钥匙串：只有示例账号时完全不访问；启动参数指定开发用的服务 app.waftmail.native-dev，
#   从不读写正式版的 app.waftmail.desktop。
# - 不装进 /Applications，不注册登录项：没有 WAFT_SYSTEM_AUTOSTART=1 时，
#   “开机自动启动”只把条目写在预览文件夹里。
# - 本地构建没有应用内更新的公钥（WAFT_UPDATER_PUBLIC_KEY），所以不检查、不下载更新。
#
# 构建时拿着 native 工作区的构建锁（scripts/locked.sh），只到构建好的程序复制进预览文件夹为止；
# 预览版运行的是这份副本，别人之后的构建不会替换掉正在运行的程序。
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
native="$(cd "$here/.." && pwd)"
preview="$HOME/Library/Application Support/WaftMail Native Preview"
data="$preview/data"
bin="$preview/bin/waftmail-native"
log="$preview/waft.log"
service="app.waftmail.native-dev"

mode=open
for arg in "$@"; do
  case "$arg" in
    --fresh) mode=fresh ;;
    --remove) mode=remove ;;
    -h | --help)
      sed -n '2,7p' "$0" | sed 's/^# \{0,1\}//'
      exit 0
      ;;
    *)
      echo "不认识的参数：$arg（可用 --fresh、--remove）" >&2
      exit 2
      ;;
  esac
done

case "$preview" in
  *app.waftmail*)
    echo "预览文件夹不能放在正式版的数据目录里：$preview" >&2
    exit 1
    ;;
esac

# 预览版是否开着（按复制进预览文件夹的程序路径找）。
running() {
  pgrep -f -- "$bin" >/dev/null 2>&1
}

remove_preview() {
  if running; then
    echo "预览版还开着。先在它的窗口里按 ⌘Q 退出，再运行一次。" >&2
    exit 1
  fi
  case "$preview" in
    "$HOME/Library/Application Support/WaftMail Native Preview") rm -rf -- "$preview" ;;
    *)
      echo "意外的预览文件夹路径，没有删除：$preview" >&2
      exit 1
      ;;
  esac
}

keychain_note() {
  if security find-generic-password -s "$service" >/dev/null 2>&1; then
    echo "钥匙串里有开发用服务 $service 的条目（正式版的不受影响），可能是开发测试留下的。要删除，可以重复运行"
    echo "  security delete-generic-password -s $service"
    echo "直到提示找不到为止，或在“钥匙串访问”里搜索 $service 删除。"
  fi
}

if [ "$mode" = remove ]; then
  remove_preview
  echo "已删除预览文件夹：$preview"
  keychain_note
  exit 0
fi
if [ "$mode" = fresh ]; then
  remove_preview
  echo "已清空预览文件夹，会重新放入示例邮件。"
fi

already=0
if running; then
  already=1
  echo "预览版已经开着；再打开一次只会把它的窗口带到前面。"
fi

# 构建 release 版（默认功能），并把这次构建出的程序复制进预览文件夹。
command -v cargo >/dev/null 2>&1 || export PATH="$HOME/.cargo/bin:$PATH"
if ! command -v cargo >/dev/null 2>&1; then
  echo "找不到 cargo：需要先装 Rust 工具链（rustup）。" >&2
  exit 1
fi
mkdir -p "$preview/bin"
messages="$(mktemp -t waftmail-native-build)"
trap 'rm -f "$messages"' EXIT
echo "正在构建 release 版（第一次可能要几分钟）…"
if ! built="$(
  cd "$native"
  env -u WAFT_UPDATER_PUBLIC_KEY scripts/locked.sh sh -c '
    set -e
    cargo build --release -p waftmail-native --message-format=json-render-diagnostics >"$1"
    exe=$(sed -n "s/.*\"executable\":\"\([^\"]*\/waftmail-native\)\".*/\1/p" "$1" | tail -1)
    [ -n "$exe" ] && [ -x "$exe" ] || { echo "没找到构建出的 waftmail-native" >&2; exit 1; }
    cp "$exe" "$2.new" && mv -f "$2.new" "$2"
    echo "$exe"
  ' sh "$messages" "$bin"
)"; then
  echo "构建没有成功（原因见上面编译器的输出），预览版没有打开。" >&2
  if [ -x "$bin" ]; then
    echo "上次构建好的预览版还在，可以直接打开：\"$bin\" --data-dir \"$data\" --seed --keychain native-dev" >&2
  fi
  exit 1
fi
echo "已构建：$built"

# 启动：示例邮箱（--seed 只在没有账号时放入），钥匙串用开发服务；
# 清掉所有 WAFT_* 环境变量（测试用的开关，如 WAFT_SYSTEM_AUTOSTART）。
launch_env=(env)
for name in $(env | sed -n 's/^\(WAFT_[A-Za-z0-9_]*\)=.*/\1/p'); do
  launch_env+=(-u "$name")
done
printf '\n--- %s 打开预览版 ---\n' "$(date '+%Y-%m-%d %H:%M:%S')" >>"$log"
nohup "${launch_env[@]}" "$bin" --data-dir "$data" --seed --keychain native-dev >>"$log" 2>&1 </dev/null &
pid=$!
disown "$pid" 2>/dev/null || true

# 几秒内退出说明没能打开（日志里有原因），或者把窗口交给了已经开着的那一个。
handed_over=0
for i in $(seq 1 20); do
  sleep 0.5
  if ! kill -0 "$pid" 2>/dev/null; then
    if running; then
      handed_over=1
      break
    fi
    echo "预览版没能打开，日志最后几行：" >&2
    tail -n 20 "$log" >&2
    exit 1
  fi
  # 新打开的：3 秒还在就是开好了；已经开着时，等它把窗口交过去再退出。
  if [ "$already" = 0 ] && [ "$i" -ge 6 ]; then
    break
  fi
done
if [ "$handed_over" = 1 ]; then
  status="已经开着的预览版（进程 $(pgrep -f -- "$bin" | head -1 || true)）已把窗口带到前面。"
else
  status="预览版已打开（进程 ${pid}）。"
fi

cat <<EOF

$status
  数据：    $data
  日志：    $log
  程序：    $bin
  钥匙串：  只有示例账号时不访问；指定的是开发用的服务 $service

示例邮箱里的邮件和账号都是虚构的，示例账号不会连接任何服务器。
退出：在 Waft 窗口里按 ⌘Q（关掉窗口不会退出，Waft 会留在后台；点 Dock 图标可以把窗口找回来）。
重置：退出后运行  $0 --fresh
删除：退出后运行  $0 --remove
EOF
