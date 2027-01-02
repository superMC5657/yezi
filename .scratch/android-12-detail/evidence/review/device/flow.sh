# usage: flow.sh <install|browse folder> <script> <record> [args]; runs one device script and keeps its output
. /c/Y11/emuenv.sh; export NO_PROXY='*' PATH="/e/envs/android_sdk/platform-tools:$PATH"
d=$1 s=$2 r=$3; shift 3; mkdir -p /c/Y12R/device/$d
OUT="C:\\Y12R\\device\\$d" timeout 200 python -X utf8 C:/Y12R/rv/$s.py "$@" > /c/Y12R/device/$r.txt 2>&1; echo "$r exit $?"
