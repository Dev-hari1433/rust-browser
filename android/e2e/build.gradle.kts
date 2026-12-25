plugins {
    alias(libs.plugins.android.application)
}

// Tests of the release APK, exactly as it is handed out. They are an app of their own
// that instruments itself and uses the browser from outside, like a person does. The
// browser needs no test code for that, and does not have to be built again.
android {
    namespace = "dev.rustbrowser.e2e"
    compileSdk {
        version = release(37) { minorApiLevel = 2 }
    }

    defaultConfig {
        applicationId = "dev.rustbrowser.e2e"
        minSdk = 26
        targetSdk = 36
        versionCode = 1
        versionName = "1"
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
}

dependencies {
    implementation(libs.androidx.test.ext.junit)
    implementation(libs.androidx.test.runner)
    implementation(libs.androidx.test.uiautomator)
}
