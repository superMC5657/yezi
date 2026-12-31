package com.yezi.mobile

import android.os.Build

internal fun isBootstrapFailure(error: Throwable): Boolean =
    Build.VERSION.SDK_INT >= 26 && error is BootstrapMethodError
