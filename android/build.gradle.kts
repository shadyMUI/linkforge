// Root build script for the LinkForge Android companion app (Phase 2).
//
// Pinned toolchain (see docs/ARCHITECTURE.md §3.4):
//   Gradle 8.14.3 · AGP 8.13.2 · Kotlin 2.5.0 · JDK 17 · compileSdk 36 · minSdk 30
//
// Only plugin resolution and shared project-wide configuration live here.
// The :app module owns its own android { } block from Phase 2 on.

import org.gradle.api.tasks.Delete
import org.gradle.api.plugins.JavaPluginExtension
import org.gradle.jvm.toolchain.JavaLanguageVersion

plugins {
    id("com.android.application") version "8.13.2" apply false
    id("org.jetbrains.kotlin.android") version "2.5.0" apply false
    // Kotlin 2.x requires the standalone Compose compiler plugin; its version
    // always tracks the Kotlin version.
    id("org.jetbrains.kotlin.plugin.compose") version "2.5.0" apply false
    id("org.jetbrains.kotlin.plugin.serialization") version "2.5.0" apply false
}

// Every module compiles against JDK 17 bytecode. Compose and AndroidX in this
// project do not require anything newer, and JDK 17 keeps the Gradle daemon
// requirements low.
subprojects {
    plugins.withId("java") {
        extensions.configure<JavaPluginExtension> {
            toolchain.languageVersion.set(JavaLanguageVersion.of(17))
        }
    }
    // AGP rejects `options.release` for JavaCompile because it sets up the
    // Android bootclasspath itself; the :app module pins Java 17 through its
    // own sourceCompatibility/targetCompatibility.
    plugins.withId("com.android.application") {
        tasks.withType<JavaCompile>().configureEach {
            options.encoding = "UTF-8"
        }
    }
    tasks.withType<org.jetbrains.kotlin.gradle.tasks.KotlinCompile>().configureEach {
        compilerOptions {
            jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
            freeCompilerArgs.addAll("-Xjvm-default=all")
        }
    }
}

tasks.register<Delete>("clean") {
    delete(rootProject.layout.buildDirectory)
    delete(rootProject.file("app/build"))
}
