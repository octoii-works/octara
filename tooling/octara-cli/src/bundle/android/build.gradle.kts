plugins {
    id("com.android.application") version "9.2.0"
    id("org.jetbrains.kotlin.plugin.compose") version "2.2.10"
}

val bridgeSources = file("bridge-sources.txt").readLines()

android {
    namespace = "dev.octara.app"
    compileSdk = 37

    defaultConfig {
        applicationId = providers.gradleProperty("octaraApplicationId").get()
        minSdk = 34
        targetSdk = 34
        versionCode = 1
        versionName = providers.gradleProperty("octaraVersion").get()
        ndk.abiFilters.add(providers.gradleProperty("octaraAbi").get())
    }

    sourceSets.named("main") {
        manifest.srcFile("AndroidManifest.xml")
        java.directories.addAll(bridgeSources)
        kotlin.directories.addAll(bridgeSources)
        jniLibs.directories.add("jni")
        res.directories.add("res")
        assets.directories.add("assets")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    buildFeatures {
        compose = true
    }

    providers.gradleProperty("octaraDebugKeystore").orNull?.let { keystore ->
        signingConfigs.named("debug") {
            storeFile = file(keystore)
            storePassword = "android"
            keyAlias = "androiddebugkey"
            keyPassword = "android"
        }
    }
}

dependencies {
    implementation(platform("androidx.compose:compose-bom:2025.12.01"))
    implementation("androidx.compose.material3:material3")
    implementation("androidx.activity:activity-compose:1.12.4")
}
