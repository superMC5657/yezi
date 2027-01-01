# +13 hour refresh over one direct address, so the anonymous quota is not shared with proxy exits
cd /z/rust_workplace/yezi; . /c/Y11/emuenv.sh; export PATH="/e/envs/android_sdk/platform-tools:$PATH" NO_PROXY='*' OUT='C:\Y11\device-r2\install'
q() { curl -s --noproxy '*' https://api.github.com/rate_limit | python -c "import json,sys; print(json.load(sys.stdin)['resources']['core']['remaining'])"; }
adb -s $S shell "settings put global http_proxy :0; cmd connectivity airplane-mode disable; svc wifi enable; svc data enable; sleep 4"
adb -s $S shell 'settings put global auto_time 0; su 0 date @$(( $(date +%s) + 46800 ))'
echo "direct quota $(q)"
timeout 110 python -X utf8 C:/Y11/rv/j6.py online > C:/Y11/device-r2/install-later-online.txt 2>&1; echo "later online exit $?, direct quota $(q)"
adb -s $S shell 'su 0 date @$(( $(date +%s) - 46800 )); settings put global auto_time 1; date'
