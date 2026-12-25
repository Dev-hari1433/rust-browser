plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
}

/** The one processor type of this build. GeckoView has a library of its own for each. */
val abi = providers.gradleProperty("abi").getOrElse("arm64-v8a")
require(abi in listOf("arm64-v8a", "x86_64")) { "abi must be arm64-v8a or x86_64" }

android {
    namespace = "dev.rustbrowser"
    compileSdk = 36
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "dev.rustbrowser"
        minSdk = 26
        targetSdk = 36
        versionCode = 4
        versionName = "0.4.0"
        ndk { abiFilters += abi }
    }
    buildTypes {
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            signingConfig = signingConfigs.getByName("debug")
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
        }
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

kotlin {
    jvmToolchain(17)
}

dependencies {
    implementation("org.mozilla.geckoview:geckoview-$abi:${libs.versions.geckoview.get()}")
}
