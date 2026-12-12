plugins {
    id("com.android.application")
    id("org.jetbrains.kotlin.android")
}

android {
    namespace = "com.ferry.app"
    compileSdk = 34

    defaultConfig {
        applicationId = "com.ferry.app"
        minSdk = 30 // AccessibilityService.takeScreenshot needs Android 11
        targetSdk = 34
        versionCode = 4
        versionName = "0.3.1"
    }
    // The release key lives outside the repo: set ferryStoreFile, ferryStorePassword and ferryKeyAlias in
    // ~/.gradle/gradle.properties. Without them only the debug build can be made.
    val store = providers.gradleProperty("ferryStoreFile").orNull
    if (store != null) {
        signingConfigs.create("release") {
            storeFile = file(store)
            storePassword = providers.gradleProperty("ferryStorePassword").get()
            keyAlias = providers.gradleProperty("ferryKeyAlias").get()
            keyPassword = storePassword
            enableV3Signing = true // lets a future key rotation work
        }
        buildTypes.getByName("release").signingConfig = signingConfigs.getByName("release")
    }
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }
    kotlinOptions { jvmTarget = "17" }
}

dependencies {
    // QR scanner that works without Google Play Services (Apache-2.0), https://github.com/journeyapps/zxing-android-embedded
    implementation("com.journeyapps:zxing-android-embedded:4.3.0")
}
