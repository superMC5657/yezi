cd /z/rust_workplace/yezi
. /c/Y11/emuenv.sh; export NO_PROXY='*' PATH="/e/envs/android_sdk/platform-tools:$PATH"
D=C:/Y11/${DEV:-device-r2}
off() { adb -s $S shell "settings put global http_proxy :0; cmd connectivity airplane-mode enable; svc wifi disable; svc data disable; sleep 3; dumpsys connectivity | grep -i 'Active default'"; }
on() { adb -s $S shell "settings put global http_proxy 10.0.2.2:7890; cmd connectivity airplane-mode disable; svc wifi enable; svc data enable; sleep 6"; }
put() { adb -s $S install -r "C:\\Y11\\${PRE:-r2}-$1.apk" | tail -1; adb -s $S shell 'sha256sum $(pm path com.yezi.mobile.debug | cut -d: -f2)'; }
run() { OUT="$D\\$1" timeout 110 python -X utf8 C:/Y11/rv/$2.py $3 > $D/$4.txt 2>&1; echo "$4 exit $?"; }
case $1 in
1) rm -rf $D; mkdir -p $D; off; adb -s $S uninstall com.yezi.mobile.debug; put install; run install j1 "" install-offline
   on; run install j3 "" install-online; run install j7 "" install-rebuild; run install j2 "" install-boards;;
2) off; put browse; run browse j4 browse browse-offline; put install; run install j4 install install-reopen
   on; run install j5 "" install-languages
   off; adb -s $S shell 'settings put global auto_time 0; su 0 date @$(( $(date +%s) + 46800 ))'; run install j6 offline install-later-offline
   on; run install j6 online install-later-online
   adb -s $S shell 'su 0 date @$(( $(date +%s) - 46800 )); settings put global auto_time 1'; off;;
esac
