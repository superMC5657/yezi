package org.yezi.readertest;

import android.app.Activity;
import android.app.Instrumentation;
import android.os.Build;
import android.os.Bundle;
import com.yezi.mobile.ApkInspectionKt;
import java.io.BufferedReader;
import java.io.File;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.InputStreamReader;
import org.json.JSONArray;
import org.json.JSONObject;

/** Self-targeting archive reader test for apk_samples.py. */
public final class ReaderTest extends Instrumentation {
    @Override public void onCreate(Bundle args) {
        // Android adds WebView resources to the process, including its own manifest.
        new android.webkit.WebView(getTargetContext()).destroy();
        start();
    }

    private void expect(boolean ok, String details) {
        if (!ok) throw new AssertionError(details);
    }

    private JSONObject read(String sample, boolean readable) throws Exception {
        String id = String.format("%032x", sample.hashCode());
        File dir = new File(getTargetContext().getFilesDir(), "yezi/apk-downloads/" + id);
        expect(dir.mkdirs() || dir.isDirectory(), "mkdir");
        File file = new File(dir, "candidate.apk");
        try (InputStream in = getTargetContext().getAssets().open(sample + ".apk");
             FileOutputStream out = new FileOutputStream(file)) {
            byte[] buffer = new byte[8192];
            int count;
            while ((count = in.read(buffer)) > 0) out.write(buffer, 0, count);
        }
        try {
            JSONObject facts = ApkInspectionKt.inspectApk(getTargetContext(), id);
            expect(readable, sample + " unexpectedly accepted");
            return facts;
        } catch (Exception failure) {
            if (readable) throw new IllegalStateException(sample, failure);
            return null;
        } finally {
            expect(file.delete(), "cleanup");
        }
    }

    @Override public void onStart() {
        Bundle result = new Bundle();
        try (BufferedReader lines = new BufferedReader(new InputStreamReader(
                getTargetContext().getAssets().open("identity")))) {
            String expected = lines.readLine();
            String signer = lines.readLine();
            JSONObject plain = read("plain", true);
            result.putString("plain", plain.toString());
            expect(plain.getString("package_name").equals(expected)
                && plain.getString("version_name").equals("2.5.0") && plain.getLong("version_code") == 25
                && plain.getInt("min_sdk") == 24 && !plain.getBoolean("split")
                && plain.getJSONArray("native_abis").length() == 0
                && plain.getJSONArray("signer_sha256").getString(0).equals(signer)
                && plain.getInt("device_sdk") == Build.VERSION.SDK_INT
                && plain.getJSONArray("device_abis").toString().equals(new JSONArray(Build.SUPPORTED_ABIS).toString()),
                "plain");
            expect(read("arm", true).getJSONArray("native_abis").getString(0).equals("arm64-v8a"), "arm");
            expect(read("wrong", true).getString("package_name").equals("org.yezi.other"), "wrong");
            expect(read("feature", true).getBoolean("split"), "feature");
            expect(read("required", true).getBoolean("split"), "required");
            expect(read("future", true).getInt("min_sdk") == 37, "future");
            read("misplaced", false);
            read("truncated", false);
            read("unsigned", false);
            read("broken", false);
            read("disguised", false);
            try {
                ApkInspectionKt.inspectApk(getTargetContext(), "../plain");
                throw new AssertionError("path");
            } catch (IllegalArgumentException expectedFailure) {
                result.putString("passed", "plain,arm,misplaced,truncated,wrong,feature,required,future,unsigned,broken,disguised,path");
            }
            finish(Activity.RESULT_OK, result);
        } catch (Throwable failure) {
            result.putString("failure", android.util.Log.getStackTraceString(failure));
            finish(Activity.RESULT_CANCELED, result);
        }
    }
}
