import groovy.json.JsonSlurper
import java.util.Properties

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("rust")
}

val installs = providers.gradleProperty("yeziInstall").orElse("true").get().toBooleanStrict()

// A miss is ambiguous on Android 11+ unless this exact package is declared.
// Generate both sides of the visibility check from the same validated names.
val visiblePackages = if (!installs) emptyList() else {
    val seed = file("../../../../../../assets/data/catalog.json")
    val entries = JsonSlurper().parse(seed) as List<*>
    entries.flatMap {
        val identifiers = (it as Map<*, *>)["identifiers"] as? Map<*, *>
        (identifiers?.get("android") as? List<*>)?.filterIsInstance<String>().orEmpty()
    }.filter { it.matches(Regex("[a-zA-Z][a-zA-Z0-9_]*(\\.[a-zA-Z][a-zA-Z0-9_]*)+")) }
        .distinct().sorted()
}

val tauriProperties = Properties().apply {
    val propFile = file("tauri.properties")
    if (propFile.exists()) {
        propFile.inputStream().use { load(it) }
    }
}

android {
    compileSdk = 36
    ndkVersion = "29.0.14206865"
    sourceSets.getByName("main").res.srcDir("../../../../../../assets/brand/icons/android")
    namespace = "com.yezi.mobile"
    defaultConfig {
        buildConfigField("boolean", "YEZI_INSTALL", installs.toString())
        buildConfigField("String", "YEZI_QUERIES", "\"" + visiblePackages.joinToString(",") + "\"")
        manifestPlaceholders["usesCleartextTraffic"] = "false"
        applicationId = "com.yezi.mobile"
        minSdk = 24
        targetSdk = 36
        versionCode = tauriProperties.getProperty("tauri.android.versionCode", "1").toInt()
        versionName = tauriProperties.getProperty("tauri.android.versionName", "1.0")
    }
    buildTypes {
        getByName("debug") {
            manifestPlaceholders["usesCleartextTraffic"] = "true"
            applicationIdSuffix = ".debug"
            isDebuggable = true
            isJniDebuggable = true
            isMinifyEnabled = false
            packaging {
                jniLibs.keepDebugSymbols.add("*/arm64-v8a/*.so")
                jniLibs.keepDebugSymbols.add("*/armeabi-v7a/*.so")
                jniLibs.keepDebugSymbols.add("*/x86/*.so")
                jniLibs.keepDebugSymbols.add("*/x86_64/*.so")
            }
        }
        getByName("release") {
            isMinifyEnabled = true
            proguardFiles(
                *fileTree(".") { include("**/*.pro") }
                    .plus(getDefaultProguardFile("proguard-android-optimize.txt"))
                    .toList().toTypedArray()
            )
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures {
        buildConfig = true
    }
}

abstract class InstallManifest : DefaultTask() {
    @get:Input abstract val packages: ListProperty<String>
    @get:OutputFile abstract val manifest: RegularFileProperty

    @TaskAction
    fun generate() {
        val names = packages.get()
        manifest.get().asFile.writeText("""
            <manifest xmlns:android="http://schemas.android.com/apk/res/android">
                <uses-permission android:name="android.permission.REQUEST_INSTALL_PACKAGES" />
                <uses-permission android:name="android.permission.REQUEST_DELETE_PACKAGES" />
                <queries>
                    ${names.joinToString("\n") { "<package android:name=\"$it\" />" }}
                </queries>
                <application>
                    <receiver android:name="com.yezi.mobile.InstallReceiver" android:exported="false" />
                </application>
            </manifest>
        """.trimIndent())
    }
}

if (installs) {
    androidComponents.onVariants { variant ->
        val task = tasks.register<InstallManifest>("${variant.name}InstallManifest") {
            packages.set(visiblePackages)
        }
        variant.sources.manifests.addGeneratedManifestFile(task, InstallManifest::manifest)
    }
}

kotlin {
    compilerOptions.jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
}

configurations.configureEach {
    exclude(group = "com.google.android.material", module = "material")
}

rust {
    rootDirRel = "../../../"
}

dependencies {
    testImplementation("junit:junit:4.13.2")
    implementation("androidx.webkit:webkit:1.14.0")
    implementation("androidx.appcompat:appcompat:1.7.1")
    implementation("androidx.activity:activity-ktx:1.10.1")
    implementation("androidx.lifecycle:lifecycle-process:2.10.0")
}

apply(from = "tauri.build.gradle.kts")
