// Standalone build for the Pro Mode shell server (constructs the
// `linkforge-shell.dex` asset that ships inside the desktop binary).
//
// Hard constraint: the finished dex MUST stay below 150 KB, therefore this
// project has ZERO runtime dependencies. No AndroidX, no Kotlin stdlib, no
// protobuf-javalite: the wire encoder for the shell channel is hand-written
// Java (Phase 4) and is compiled against `android.jar` only.
//
// Commands:
//   ./gradlew -p android-shell-server buildDex
//   ./gradlew -p android-shell-server verifyDexBudget

import java.util.Properties
import org.gradle.api.tasks.bundling.Jar
import org.gradle.api.tasks.compile.JavaCompile

plugins {
    java
}

group = "com.linkforge.shell"
version = "0.1.0"

val androidApiLevel = 36
val minApiLevel = 30
val dexSizeBudgetBytes = 150L * 1024L

java {
    toolchain {
        languageVersion.set(JavaLanguageVersion.of(17))
    }
}

// The Android SDK is located through ANDROID_HOME / ANDROID_SDK_ROOT, or the
// usual `local.properties` file (repository root or this project directory).
val sdkDir: File by lazy {
    fun fromLocalProperties(file: File): String? {
        if (!file.isFile) return null
        val props = Properties()
        file.inputStream().use { props.load(it) }
        return props.getProperty("sdk.dir")?.takeIf { it.isNotBlank() }
    }

    val candidates = listOfNotNull(
        System.getenv("ANDROID_HOME"),
        System.getenv("ANDROID_SDK_ROOT"),
        fromLocalProperties(rootProject.file("local.properties")),
        fromLocalProperties(rootProject.file("../local.properties")),
    )
    val resolved = candidates.firstOrNull { it.isNotBlank() }
        ?: throw GradleException(
            "Android SDK not found: set ANDROID_HOME or add sdk.dir to local.properties",
        )
    File(resolved).also {
        if (!it.isDirectory) {
            throw GradleException("Android SDK path is not a directory: $it")
        }
    }
}

val androidJar: File by lazy {
    File(sdkDir, "platforms/android-$androidApiLevel/android.jar").also {
        if (!it.isFile) {
            throw GradleException("Missing $it — install 'Android SDK Platform $androidApiLevel'")
        }
    }
}

val d8Executable: File by lazy {
    val buildTools = File(sdkDir, "build-tools")
    val newest = buildTools.listFiles()
        ?.filter { it.isDirectory }
        ?.maxByOrNull { it.name }
        ?: throw GradleException("No build-tools installed in $buildTools")
    val name = if (System.getProperty("os.name").lowercase().contains("win")) "d8.bat" else "d8"
    File(newest, name).also {
        if (!it.isFile) {
            throw GradleException("Missing d8 at $it — install Android build-tools 36.0.0+")
        }
    }
}

repositories {
    mavenCentral()
}

dependencies {
    // Compile-only against the platform. Nothing is bundled into the dex.
    add("compileOnly", files(androidJar))
    testImplementation("junit:junit:4.13.2")
}

sourceSets {
    main {
        java.setSrcDirs(listOf("src/main/java"))
    }
    test {
        java.setSrcDirs(listOf("src/test/java"))
    }
}

tasks.withType<JavaCompile>().configureEach {
    options.release.set(17)
    options.encoding = "UTF-8"
    // Desugaring is not needed: the code targets minSdk 30 APIs only.
    options.compilerArgs.addAll(listOf("-Xlint:all", "-Werror"))
}

val dexOutputDir = layout.buildDirectory.dir("dex")
val dexFile = dexOutputDir.map { it.file("linkforge-shell.dex") }

// d8 in build-tools 36 does not accept a classes directory as program input on
// Windows; it expects a jar or a list of class files. Pack the classes first.
val classesJar by tasks.registering(Jar::class) {
    group = "build"
    description = "Packs the compiled shell classes for d8"

    dependsOn(tasks.named("classes"))

    archiveFileName.set("linkforge-shell-classes.jar")
    destinationDirectory.set(layout.buildDirectory.dir("intermediates"))
    from(tasks.named<JavaCompile>("compileJava").map { it.destinationDirectory })
}

val buildDex by tasks.registering(Exec::class) {
    group = "build"
    description = "Converts the compiled shell server classes into linkforge-shell.dex"

    dependsOn(classesJar)

    inputs.file(classesJar.map { it.archiveFile })
    outputs.file(dexFile)

    doFirst {
        val out = dexOutputDir.get().asFile
        out.deleteRecursively()
        out.mkdirs()
    }

    // Paths are resolved here, not at configuration time, so that tasks such as
    // `gradle tasks` still work on a machine without an Android SDK.
        doFirst {
        val classes = classesJar.get().archiveFile.get().asFile
        executable = d8Executable.absolutePath
        setArgs(
            listOf(
                "--release",
                "--min-api",
                minApiLevel.toString(),
                "--lib",
                androidJar.absolutePath,
                "--output",
                dexOutputDir.get().asFile.absolutePath,
                classes.absolutePath,
            ),
        )
    }

    doLast {
        // d8 always writes `classes.dex`; the asset name is part of the
        // contract with the desktop daemon.
        val plain = File(dexOutputDir.get().asFile, "classes.dex")
        val produced = dexFile.get().asFile
        if (plain.isFile && plain != produced) {
            if (!plain.renameTo(produced)) {
                throw GradleException("could not rename $plain to $produced")
            }
        }
        if (!produced.isFile) {
            throw GradleException("d8 did not produce $produced")
        }
    }
}

val verifyDexBudget by tasks.registering {
    group = "verification"
    description = "Fails when linkforge-shell.dex exceeds the 150 KB budget"
    dependsOn(buildDex)
    doLast {
        val size = dexFile.get().asFile.length()
        logger.lifecycle("linkforge-shell.dex = $size bytes (budget $dexSizeBudgetBytes)")
        if (size > dexSizeBudgetBytes) {
            throw GradleException(
                "linkforge-shell.dex is $size bytes, over the $dexSizeBudgetBytes byte budget",
            )
        }
    }
}

tasks.named("check") {
    dependsOn(verifyDexBudget)
}
