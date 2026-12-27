import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.android.test)
}

// How fast the app starts and scrolls, the profile that makes it so, and what a screen reader finds: see scripts/measure.sh.
android {
    namespace = "app.waftmail.measure"
    compileSdk {
        version = release(libs.versions.compileSdk.get().toInt()) { minorApiLevel = 2 }
    }
    targetProjectPath = ":app"
    experimentalProperties["android.experimental.self-instrumenting"] = true

    defaultConfig {
        minSdk = libs.versions.minSdk.get().toInt()
        targetSdk = libs.versions.targetSdk.get().toInt()
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        // An emulator's times only compare with its own.
        testInstrumentationRunnerArguments["androidx.benchmark.suppressErrors"] = "EMULATOR"
    }

    buildTypes {
        create("measured") {
            isDebuggable = true
            signingConfig = signingConfigs.getByName("debug")
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_21
        targetCompatibility = JavaVersion.VERSION_21
    }
}

kotlin {
    compilerOptions { jvmTarget = JvmTarget.JVM_21 }
}

androidComponents {
    beforeVariants { it.enable = it.buildType == "measured" }
}

dependencies {
    implementation(libs.benchmark.macro)
    implementation(libs.uiautomator)
    implementation(libs.androidx.test.runner)
    implementation(libs.junit)
}
