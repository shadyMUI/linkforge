// LinkForge companion app (Android 11+).
//
// Builds the Rust core for the three supported ABIs before the app is packaged:
//   ./gradlew :app:assembleDebug
// The task needs `cargo-ndk` and an Android NDK. To compile only the Kotlin
// sources on a machine without the NDK:
//   ./gradlew :app:compileDebugKotlin -Plinkforge.skipRust

plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
    id("org.jetbrains.kotlin.plugin.compose")
}

android {
    namespace = "com.linkforge.app"
    compileSdk = 36

    defaultConfig {
        applicationId = "com.linkforge.app"
        minSdk = 30
        targetSdk = 36
        versionCode = 13
        versionName = "0.1.12"
    }

    buildFeatures {
        aidl = true
        compose = true
        buildConfig = true
    }

    sourceSets {
        getByName("main") {
            // The Pro Mode shell server runs inside the Shizuku UserService
            // process, so its classes ship in the app APK too.
            java.srcDir("../../android-shell-server/src/main/java")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildTypes {
        release {
            isMinifyEnabled = false
            // No release key exists yet. The debug key of this machine lets the
            // APK install over the builds already on a phone; it must not be
            // used for a store.
            signingConfig = signingConfigs.getByName("debug")
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
    }

    packaging {
        resources.excludes += setOf("/META-INF/{AL2.0,LGPL2.1}")
    }
}

dependencies {
    // Compose 1.13 (BOM 2026.x) needs compileSdk 37 and AGP 9.1; the pinned
    // toolchain here is compileSdk 36 with AGP 8.13, so stay on Compose 1.9.
    val composeBom = platform("androidx.compose:compose-bom:2025.09.01")
    implementation(composeBom)

    implementation("androidx.core:core-ktx:1.17.0")
    implementation("androidx.activity:activity-compose:1.11.0")
    implementation("androidx.lifecycle:lifecycle-runtime-ktx:2.9.4")
    implementation("androidx.lifecycle:lifecycle-runtime-compose:2.9.4")
    implementation("androidx.lifecycle:lifecycle-viewmodel-compose:2.9.4")
    implementation("androidx.lifecycle:lifecycle-viewmodel-ktx:2.9.4")
    implementation("androidx.compose.ui:ui")
    implementation("androidx.compose.ui:ui-tooling-preview")
    implementation("androidx.compose.material3:material3")
    debugImplementation("androidx.compose.ui:ui-tooling")

    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")

    implementation("androidx.camera:camera-core:1.5.2")
    implementation("androidx.camera:camera-camera2:1.5.2")
    implementation("androidx.camera:camera-lifecycle:1.5.2")
    implementation("androidx.camera:camera-view:1.5.2")
    implementation("com.google.zxing:core:3.5.4")

    // Shizuku lets the phone start the Pro Mode shell server without a PC.
    implementation("dev.rikka.shizuku:api:13.1.5")
    implementation("dev.rikka.shizuku:provider:13.1.5")

    // UniFFI 0.28 runtime. The AAR ships libjnidispatch.so for every ABI.
    implementation("net.java.dev.jna:jna:5.19.1@aar")

    testImplementation("junit:junit:4.13.2")
}

val repoRoot = rootProject.projectDir.parentFile
val skipRust = project.hasProperty("linkforge.skipRust")

// Cross-compiles crates/core-uniffi into app/src/main/jniLibs. The uniffi
// Kotlin bindings are checked in at src/main/java/uniffi/linkforge_core and are
// regenerated from the host library with:
//   cargo run -p core-uniffi --features cli --bin uniffi-bindgen -- generate \
//       --library target/debug/linkforge_core.dll --language kotlin \
//       --out-dir android/app/src/main/java
val cargoNdkBuild = tasks.register<Exec>("cargoNdkBuild") {
    group = "linkforge"
    description = "Builds liblinkforge_core.so for arm64-v8a, armeabi-v7a and x86_64."
    workingDir = repoRoot
    commandLine(
        "cargo", "ndk",
        "-t", "arm64-v8a",
        "-t", "armeabi-v7a",
        "-t", "x86_64",
        "-o", "android/app/src/main/jniLibs",
        "build", "--release", "-p", "core-uniffi",
    )
    onlyIf { !skipRust }
}

tasks.named("preBuild").configure {
    dependsOn(cargoNdkBuild)
}
