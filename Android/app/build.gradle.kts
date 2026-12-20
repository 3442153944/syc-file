// build.gradle.kts (app)
import java.io.FileInputStream
import java.util.Properties

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
}


// 版本名是唯一需要手改的地方；versionCode 由它推出：主*10000 + 次*100 + 修订（1.3.1 → 10301）。
// 应用更新靠 versionCode 比大小：桌面端发布页按同一规则从版本名算出版本号，两边必须一致，
// 否则装上新包后读到的 versionCode 仍是旧值，会一直提示有更新，系统也会因版本号相同/更低拒绝覆盖安装。
val appVersionName = "1.6.2"
val appVersionCode = appVersionName.split(".").map { it.toInt() }.let { (major, minor, patch) ->
    major * 10000 + minor * 100 + patch
}

// 本机签名配置（不进 git）：Android/keystore.properties
val keystorePropertiesFile = rootProject.file("keystore.properties")
val keystoreProperties = Properties().apply {
    if (keystorePropertiesFile.exists()) {
        FileInputStream(keystorePropertiesFile).use { load(it) }
    }
}

// 在 Android Studio 直接执行 release 任务时，同样要求本机签名配置，避免产出未签名包。
val releaseTasksRequested = gradle.startParameter.taskNames.any { it.contains("Release", ignoreCase = true) }
if (releaseTasksRequested && !keystorePropertiesFile.exists()) {
    throw GradleException(
        "Release build requires Android/keystore.properties (storeFile/storePassword/keyAlias/keyPassword). " +
            "Create it locally; it is gitignored. See Android/APP-SIGNING-CERT.md."
    )
}

android {
    namespace = "com.sunyuanling.filesync"
    compileSdk = 37

    signingConfigs {
        create("release") {
            if (keystorePropertiesFile.exists()) {
                storeFile = rootProject.file(keystoreProperties.getProperty("storeFile"))
                storePassword = keystoreProperties.getProperty("storePassword")
                keyAlias = keystoreProperties.getProperty("keyAlias")
                keyPassword = keystoreProperties.getProperty("keyPassword")
            }
        }
    }

    defaultConfig {
        applicationId = "com.sunyuanling.filesync"
        minSdk = 26 // POI 5.x / log4j-api 用 invoke-polymorphic（MethodHandle），Android dex 仅在 API≥26 支持
        targetSdk = 37
        versionCode = appVersionCode
        versionName = appVersionName

        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
    }

    buildTypes {
        create("meshTest") {
            initWith(getByName("debug"))
            applicationIdSuffix = when {
                providers.gradleProperty("runtimeTest").orNull == "true" -> ".runtime.meshtest"
                providers.gradleProperty("pairTest").orNull == "true" -> ".pair.meshtest"
                else -> ".meshtest"
            }
            matchingFallbacks += listOf("debug")
        }
        release {
            if (keystorePropertiesFile.exists()) {
                signingConfig = signingConfigs.getByName("release")
            }
            isMinifyEnabled = false
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro"
            )
        }
    }
    testBuildType = if (providers.gradleProperty("meshTest").orNull == "true") "meshTest" else "debug"
    sourceSets.getByName("main").assets.srcDir(layout.buildDirectory.dir("generated/fileSyncSettings").get().asFile)
    sourceSets.getByName("meshTest").res.srcDir("src/debug/res")
    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_11
        targetCompatibility = JavaVersion.VERSION_11
        // POI 用到 java.time 等 API，minSdk 24 需核心库脱糖
        isCoreLibraryDesugaringEnabled = true
    }
    buildFeatures {
        compose = true
    }
    kotlin {
        compilerOptions {
            jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_11)
        }
    }
    // POI / xmlbeans / commons-* 携带重复的 license/notice/version 元数据，打包时需去重。
    // 注意：不要排除 .xsb（xmlbeans 编译后的 schema，运行期加载）与 META-INF/services（ServiceLoader 工厂），否则 OOXML 解析会崩。
    packaging {
        jniLibs.useLegacyPackaging = true
        resources {
            excludes += setOf(
                "META-INF/DEPENDENCIES",
                "META-INF/LICENSE",
                "META-INF/LICENSE.txt",
                "META-INF/license.txt",
                "META-INF/NOTICE",
                "META-INF/NOTICE.txt",
                "META-INF/notice.txt",
                "META-INF/*.kotlin_module",
                "META-INF/versions/**"
            )
        }
    }
}

dependencies {
    implementation(libs.androidx.compose.foundation)
    implementation(libs.androidx.compose.runtime)
    // Core Android
    implementation(libs.androidx.core.ktx)
    implementation(libs.androidx.lifecycle.runtime.ktx)
    implementation(libs.androidx.activity.compose)

    // Compose
    implementation(platform(libs.androidx.compose.bom))
    implementation(libs.androidx.compose.ui)
    implementation(libs.androidx.compose.ui.graphics)
    implementation(libs.androidx.compose.ui.tooling.preview)
    implementation(libs.androidx.compose.material3)
    implementation(libs.androidx.compose.material3.adaptive.navigation.suite)
    implementation(libs.androidx.compose.runtime.saveable)
    implementation(libs.androidx.compose.material.icons.extended)

    // Lifecycle & ViewModel
    implementation(libs.androidx.lifecycle.viewmodel.compose)
    implementation(libs.androidx.lifecycle.runtime.compose)
    implementation(libs.androidx.lifecycle.viewmodel.ktx)
    implementation(libs.androidx.material3)
    implementation(libs.androidx.navigation.runtime.ktx)

    // Coroutines
    implementation(libs.kotlinx.coroutines.android)
    implementation(libs.kotlinx.coroutines.core)

    // DataStore
    implementation(libs.androidx.datastore.preferences)

    // Network
    implementation("com.wireguard.android:tunnel:1.0.20260102")
    implementation(libs.okhttp)
    implementation(libs.kotlinx.serialization.json)

    // BLAKE3（分片上传：叶子/Merkle树根/整文件哈希，与服务端 sync_core 一致）
    implementation(libs.blake3)

    // Testing
    testImplementation(libs.junit)
    androidTestImplementation(libs.androidx.junit)
    androidTestImplementation(libs.androidx.espresso.core)
    androidTestImplementation(platform(libs.androidx.compose.bom))
    androidTestImplementation(libs.androidx.compose.ui.test.junit4)

    // Debug
    debugImplementation(libs.androidx.compose.ui.tooling)
    debugImplementation(libs.androidx.compose.ui.test.manifest)
    if (providers.gradleProperty("runtimeTest").orNull == "true") {
        // 隔离界面测试使用空 Activity，避免主界面启动时跳转到系统权限设置页。
        add("meshTestImplementation", libs.androidx.compose.ui.test.manifest)
    }

    //路由
    implementation(libs.androidx.navigation.compose)
    implementation(libs.okio)
    implementation(libs.coil)
    implementation(kotlin("reflect"))

    // 预览：Media3（视频/音频流式播放）
    implementation(libs.androidx.media3.exoplayer)
    implementation(libs.androidx.media3.ui)

    // 预览：Apache POI（Office 文档应用内解析）
    implementation(libs.poi.ooxml)
    implementation(libs.poi.scratchpad)

    // 核心库脱糖（POI 的 java.time 等）
    coreLibraryDesugaring(libs.desugar.jdk.libs)
}

// Android Studio / Gradle 直接构建时，先编译 sys_core 并静态链接进 JNI .so。
val rustJniBuildScript = rootProject.file("build.ps1")
val rustJniOutputDir = rootProject.file("app/src/main/jniLibs")
val buildRustJni = tasks.register<Exec>("buildRustJni") {
    group = "build"
    description = "Compile sync_core into Android JNI libraries via cargo-ndk (static link)"
    workingDir = rootProject.projectDir
    commandLine(
        "powershell.exe",
        "-NoProfile",
        "-ExecutionPolicy", "Bypass",
        "-File", rustJniBuildScript.absolutePath,
        "-NativeOnly"
    )
    inputs.files(
        rootProject.fileTree("build.ps1"),
        rootProject.fileTree("sync_core_jni") { include("**/*.rs", "Cargo.toml", "Cargo.lock", "build.rs") },
        rootProject.fileTree(rootProject.projectDir.parentFile.resolve("sys_core")) {
            include("**/*.rs", "**/*.sql", "Cargo.toml", "Cargo.lock", "build.rs")
        }
    )
    outputs.dir(rustJniOutputDir)
    onlyIf { System.getProperty("os.name").startsWith("Windows") }
}
tasks.named("preBuild").configure { dependsOn(buildRustJni) }

val packageFileSyncSettings = tasks.register<Zip>("packageFileSyncSettings") {
    from(rootProject.file("ksu-module")) { include("module.prop", "action.sh") }
    archiveFileName.set("FileSync-Settings.zip")
    destinationDirectory.set(layout.buildDirectory.dir("generated/fileSyncSettings"))
    isPreserveFileTimestamps = false
    isReproducibleFileOrder = true
}
tasks.named("preBuild").configure { dependsOn(packageFileSyncSettings) }
