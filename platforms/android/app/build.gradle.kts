plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "dev.nilk"
    compileSdk = 36
    // Same NDK cargo-ndk uses; lets AGP strip libnilk_hello.so.
    ndkVersion = "27.1.12297006"

    defaultConfig {
        applicationId = "dev.nilk.hello"
        minSdk = 24
        targetSdk = 36
        versionCode = 1
        versionName = "0.1.0"
        // Must match the Rust targets built by scripts/build-android.sh.
        ndk { abiFilters += listOf("arm64-v8a", "x86_64") }
    }

    buildTypes {
        release {
            // R8 is off: Rust looks up dev.nilk.* classes by name over JNI.
            // If you enable it, keep proguard-rules.pro.
            isMinifyEnabled = false
            proguardFiles("proguard-rules.pro")
            // Debug-signed so `assembleRelease` installs without a keystore.
            signingConfig = signingConfigs.getByName("debug")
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
