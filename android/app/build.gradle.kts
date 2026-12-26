import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
}

/**
 * The one processor type of a build, as `-Pabi=x86_64` for emulators. GeckoView is large
 * and published for each type separately, so an APK for all of them would help nobody.
 */
val abi = providers.gradleProperty("abi").getOrElse("arm64-v8a")
val rustTarget = when (abi) {
    "arm64-v8a" -> "aarch64-linux-android"
    "x86_64" -> "x86_64-linux-android"
    else -> error("abi must be arm64-v8a or x86_64")
}

/**
 * How to sign a release. Never in a file of this repository: pass them as Gradle
 * properties (`~/.gradle/gradle.properties`) or environment variables of the same name.
 */
fun secret(name: String): String? =
    providers.gradleProperty(name).orElse(providers.environmentVariable(name)).orNull?.takeIf(String::isNotBlank)

composeCompiler {
    stabilityConfigurationFiles.add(layout.projectDirectory.file("compose-stability.conf"))
}

android {
    namespace = "dev.rustbrowser"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }
    ndkVersion = "29.0.14206865"

    defaultConfig {
        applicationId = "dev.rustbrowser"
        minSdk = 26
        targetSdk = 36
        versionCode = 6
        versionName = "0.6.0"
        ndk { abiFilters += abi }
        buildConfigField("String", "GECKOVIEW_VERSION", "\"${libs.versions.geckoview.get()}\"")
        // Error reports name it, so that they lead to the exact source.
        buildConfigField("String", "COMMIT", "\"${providers.gradleProperty("commit").getOrElse("unknown")}\"")
    }

    signingConfigs {
        secret("RELEASE_STORE_FILE")?.let { store ->
            create("release") {
                storeFile = file(store)
                storePassword = secret("RELEASE_STORE_PASSWORD")
                keyAlias = secret("RELEASE_KEY_ALIAS")
                keyPassword = secret("RELEASE_KEY_PASSWORD") ?: storePassword
            }
        }
    }

    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            // Until there is a key, the debug key makes it possible to install a release.
            signingConfig = signingConfigs.findByName("release") ?: signingConfigs.getByName("debug")
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures {
        buildConfig = true
        compose = true
    }
    packaging {
        resources.excludes += "/META-INF/{AL2.0,LGPL2.1}"
        // Compressed, because the engine's library alone would make the APK 200 MB to
        // download. Android unpacks it when installing.
        jniLibs.useLegacyPackaging = true
    }
    lint {
        // Into the log of the build, because nobody downloads a report.
        textReport = true
        // Versions change on purpose, and all together.
        disable += setOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion", "OldTargetApi")
    }
    testOptions {
        // Unit tests may log.
        unitTests.isReturnDefaultValues = true
    }
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.annotation.experimental)
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.core.splashscreen)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.compose.material.icons)
    implementation(libs.compose.material3)
    implementation(libs.compose.ui)
    implementation(libs.coroutines.android)
    implementation(if (abi == "arm64-v8a") libs.geckoview.arm64 else libs.geckoview.x64)
    implementation(libs.jna) { artifact { type = "aar" } }
    implementation(libs.zxing.core)

    testImplementation(libs.coroutines.test)
    testImplementation(libs.junit)
}

// --- Rust -------------------------------------------------------------------

/** Compiles `libbrowser_ffi.so` with cargo-ndk. */
abstract class CargoNdkBuild @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:Input abstract val target: Property<String>
    @get:Input abstract val minSdk: Property<Int>
    @get:Internal abstract val workspace: DirectoryProperty
    @get:Internal abstract val ndk: DirectoryProperty
    @get:OutputDirectory abstract val jniLibs: DirectoryProperty

    @TaskAction
    fun build() {
        val output = jniLibs.get().asFile
        // Drop the library of another processor type.
        output.deleteRecursively()
        exec.exec {
            workingDir = workspace.get().asFile
            environment("ANDROID_NDK_HOME", ndk.get().asFile.path)
            commandLine(
                "cargo", "ndk", "--platform", minSdk.get().toString(), "--target", target.get(),
                "--output-dir", output.path,
                "build", "--package", "browser-ffi", "--profile", "mobile", "--locked",
            )
        }
    }
}

/** Generates the Kotlin side of the FFI from the metadata inside the library. */
abstract class GenerateBindings @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val jniLibs: DirectoryProperty
    @get:Input abstract val abi: Property<String>
    @get:Internal abstract val workspace: DirectoryProperty
    @get:OutputDirectory abstract val kotlin: DirectoryProperty

    @TaskAction
    fun generate() {
        exec.exec {
            workingDir = workspace.get().asFile
            commandLine(
                "cargo", "run", "--quiet", "--locked", "--package", "uniffi-bindgen", "--",
                "generate", "--language", "kotlin", "--no-format",
                "--out-dir", kotlin.get().asFile.path,
                jniLibs.file("${abi.get()}/libbrowser_ffi.so").get().asFile.path,
            )
        }
    }
}

val rustWorkspace = rootProject.layout.projectDirectory.dir("..")

val cargoNdkBuild = tasks.register<CargoNdkBuild>("cargoNdkBuild") {
    group = "rust"
    description = "Builds the native library with cargo-ndk."
    target = rustTarget
    minSdk = android.defaultConfig.minSdk
    workspace = rustWorkspace
    ndk = androidComponents.sdkComponents.ndkDirectory
    jniLibs = layout.buildDirectory.dir("rust/jniLibs")
    // Cargo knows best what is out of date, and is quick when nothing is.
    outputs.upToDateWhen { false }
}

val generateBindings = tasks.register<GenerateBindings>("generateBindings") {
    group = "rust"
    description = "Generates the Kotlin bindings with UniFFI."
    jniLibs = cargoNdkBuild.flatMap { it.jniLibs }
    abi = project.providers.gradleProperty("abi").orElse("arm64-v8a")
    workspace = rustWorkspace
    kotlin = layout.buildDirectory.dir("generated/uniffi")
}

/** Gives the Android plugin a directory it can track the producer of. */
abstract class CopyLibraries @Inject constructor(private val files: FileSystemOperations) : DefaultTask() {
    @get:InputDirectory
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val from: DirectoryProperty
    @get:OutputDirectory abstract val into: DirectoryProperty

    @TaskAction
    fun copy() {
        files.sync {
            from(this@CopyLibraries.from)
            into(this@CopyLibraries.into)
        }
    }
}

androidComponents {
    onVariants { variant ->
        val name = variant.name.replaceFirstChar(Char::uppercase)
        val copy = tasks.register<CopyLibraries>("copyRustLibraries$name") {
            from = cargoNdkBuild.flatMap { it.jniLibs }
        }
        variant.sources.jniLibs?.addGeneratedSourceDirectory(copy, CopyLibraries::into)
        variant.sources.kotlin?.addGeneratedSourceDirectory(generateBindings, GenerateBindings::kotlin)
    }
}
