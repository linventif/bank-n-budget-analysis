plugins {
    id("com.android.application")
}

// CI passes -PversionCode=<number of commits that touch android/>. A higher number is an update.
val code = providers.gradleProperty("versionCode").orNull?.toInt() ?: 1

// Where the app looks for its updates: the GitHub releases of the project, or a test server.
val releases = providers.gradleProperty("releasesUrl").orNull
    ?: "https://github.com/linventif/bank-n-budget-analysis/releases"

android {
    namespace = "io.github.linventif.bks"
    compileSdk = 36

    defaultConfig {
        // Must never change: Android would install a second app next to the first one.
        applicationId = "io.github.linventif.bks"
        minSdk = 26
        // Android only accepts silent updates for a recent target: raise it every year.
        targetSdk = 36
        versionCode = code
        versionName = "1.$code"
        buildConfigField("String", "RELEASES_URL", "\"${releases.trimEnd('/')}\"")
    }

    buildTypes {
        // Left unsigned: CI signs it in a separate job, where no code of the project runs.
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"))
        }
    }

    buildFeatures {
        buildConfig = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    lint {
        warningsAsErrors = true
        // A new library version must not break CI.
        disable += setOf("GradleDependency", "NewerVersionAvailable", "AndroidGradlePluginVersion", "OldTargetApi", "ObsoleteLintCustomCheck")
        // The texts are in French.
        disable += "Typos"
    }
}

dependencies {
    implementation("androidx.activity:activity-ktx:1.12.4")
    implementation("androidx.biometric:biometric:1.1.0")
    implementation("androidx.core:core-ktx:1.17.0")
    implementation("androidx.fragment:fragment-ktx:1.8.9")
    implementation("androidx.webkit:webkit:1.15.0")
    implementation("androidx.work:work-runtime:2.11.2")
    testImplementation("junit:junit:4.13.2")
}
