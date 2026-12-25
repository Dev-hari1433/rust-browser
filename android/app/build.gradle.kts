import javax.inject.Inject
import org.gradle.process.ExecOperations

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
}

/** Android ABI name to Rust target. Build fewer with `-PrustAbis=x86_64`. */
val rustTargets = mapOf(
    "arm64-v8a" to "aarch64-linux-android",
    "x86_64" to "x86_64-linux-android",
)
val rustAbis = providers.gradleProperty("rustAbis").orNull
    ?.split(',')?.map(String::trim)
    ?: rustTargets.keys.toList()
require(rustAbis.isNotEmpty() && rustTargets.keys.containsAll(rustAbis)) {
    "rustAbis must be a comma-separated subset of ${rustTargets.keys}"
}

/**
 * How to sign a release. Never in a file of this repository: pass them as Gradle
 * properties (`~/.gradle/gradle.properties`) or environment variables of the same name.
 */
fun secret(name: String): String? =
    providers.gradleProperty(name).orElse(providers.environmentVariable(name)).orNull?.takeIf(String::isNotBlank)

android {
    namespace = "dev.rustbrowser"
    compileSdk = 36
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "dev.rustbrowser"
        minSdk = 26
        targetSdk = 36
        versionCode = 3
        versionName = "0.3.0"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        ndk { abiFilters += rustAbis }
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
            // Without a key, the build still works, and its files end in "-unsigned".
            signingConfig = signingConfigs.findByName("release")
            // Goes into the AAB next to the app, for readable crash reports in the Play Console.
            ndk { debugSymbolLevel = "SYMBOL_TABLE" }
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
        }
        // As fast as a release, but signed with the debug key so that it can be installed
        // by hand, and next to a real release.
        create("phone") {
            initWith(getByName("release"))
            applicationIdSuffix = ".phone"
            versionNameSuffix = "-phone"
            signingConfig = signingConfigs.getByName("debug")
            matchingFallbacks += "release"
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    buildFeatures { compose = true }
    packaging {
        resources.excludes += "/META-INF/{AL2.0,LGPL2.1}"
    }
}

kotlin {
    jvmToolchain(17)
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.androidx.activity.compose)
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.core.splashscreen)
    implementation(libs.androidx.customview)
    implementation(libs.androidx.lifecycle.process)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.compose.material.icons)
    implementation(libs.compose.material3)
    implementation(libs.compose.ui)
    implementation(libs.coroutines.android)
    implementation(libs.jna) { artifact { type = "aar" } }

    testImplementation(libs.junit)

    androidTestImplementation(platform(libs.compose.bom))
    androidTestImplementation(libs.androidx.test.core)
    androidTestImplementation(libs.androidx.test.ext.junit)
    androidTestImplementation(libs.androidx.test.runner)
    androidTestImplementation(libs.compose.ui.test.junit4)
    debugImplementation(libs.compose.ui.test.manifest)
}

// --- Rust -------------------------------------------------------------------

/** Compiles `libbrowser_ffi.so` for every ABI with cargo-ndk. */
abstract class CargoNdkBuild @Inject constructor(private val exec: ExecOperations) : DefaultTask() {
    /** ABI name to Rust target. */
    @get:Input abstract val targets: MapProperty<String, String>
    @get:Input abstract val minSdk: Property<Int>
    @get:Internal abstract val workspace: DirectoryProperty
    @get:Internal abstract val ndk: DirectoryProperty
    @get:OutputDirectory abstract val jniLibs: DirectoryProperty

    @TaskAction
    fun build() {
        val output = jniLibs.get().asFile
        // Drop libraries of ABIs that are no longer being built.
        output.deleteRecursively()
        val ndkHome = ndk.get().asFile
        val sysroot = ndkHome.resolve("toolchains/llvm/prebuilt").listFiles().orEmpty()
            .single(File::isDirectory).resolve("sysroot").invariantSeparatorsPath
        exec.exec {
            workingDir = workspace.get().asFile
            environment("ANDROID_NDK_HOME", ndkHome.path)
            // cargo-ndk does not tell bindgen the API level, and without it the C++
            // headers use functions that Android 8 does not have. bindgen prefers
            // this spelling of the variable to the one that cargo-ndk sets.
            targets.get().values.forEach { target ->
                environment(
                    "BINDGEN_EXTRA_CLANG_ARGS_$target",
                    "--target=$target${minSdk.get()} --sysroot=$sysroot -I$sysroot/usr/include/$target",
                )
            }
            commandLine(
                buildList {
                    addAll(listOf("cargo", "ndk", "--platform", minSdk.get().toString()))
                    targets.get().keys.forEach { addAll(listOf("--target", it)) }
                    addAll(listOf("--output-dir", output.path, "--link-libcxx-shared"))
                    addAll(listOf("build", "--package", "browser-ffi", "--profile", "mobile", "--locked"))
                },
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

// CI builds the libraries in separate jobs and passes them in.
val prebuiltJniLibs = providers.gradleProperty("prebuiltJniLibs")

val cargoNdkBuild = tasks.register<CargoNdkBuild>("cargoNdkBuild") {
    group = "rust"
    description = "Builds the native library with cargo-ndk."
    targets = rustTargets.filterKeys(rustAbis::contains)
    minSdk = android.defaultConfig.minSdk
    workspace = rustWorkspace
    ndk = androidComponents.sdkComponents.ndkDirectory
    jniLibs = layout.buildDirectory.dir("rust/jniLibs")
    // Cargo knows best what is out of date, and is quick when nothing is.
    outputs.upToDateWhen { false }
}

val nativeLibraries: Provider<Directory> =
    if (prebuiltJniLibs.isPresent) {
        layout.dir(prebuiltJniLibs.map { file(it) })
    } else {
        cargoNdkBuild.flatMap { it.jniLibs }
    }

val generateBindings = tasks.register<GenerateBindings>("generateBindings") {
    group = "rust"
    description = "Generates the Kotlin bindings with UniFFI."
    jniLibs = nativeLibraries
    abi = rustAbis.first()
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
        val copy = tasks.register<CopyLibraries>("copyRustLibraries$name") { from = nativeLibraries }
        variant.sources.jniLibs?.addGeneratedSourceDirectory(copy, CopyLibraries::into)
        variant.sources.java?.addGeneratedSourceDirectory(generateBindings, GenerateBindings::kotlin)
    }
}
