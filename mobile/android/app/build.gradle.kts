import java.util.Properties
import org.jetbrains.kotlin.gradle.dsl.JvmTarget

plugins {
    alias(libs.plugins.android.application)
    alias(libs.plugins.kotlin.compose)
    alias(libs.plugins.kotlin.serialization)
}

android {
    namespace = "app.waftmail"
    compileSdk {
        version = release(libs.versions.compileSdk.get().toInt()) { minorApiLevel = 2 }
    }
    ndkVersion = libs.versions.ndk.get()

    defaultConfig {
        applicationId = "app.waftmail.android"
        minSdk = libs.versions.minSdk.get().toInt()
        targetSdk = libs.versions.targetSdk.get().toInt()
        versionCode = 1
        versionName = "0.1.0"
        // The mail code is built for 64-bit phones only.
        ndk { abiFilters += "arm64-v8a" }
        // Whether the fictional mailbox of the mail code is in it.
        buildConfigField("boolean", "HAS_DEMO", "false")
    }

    signingConfigs {
        // Only who publishes the app has its key. On other computers the release stays unsigned.
        providers.gradleProperty("WAFT_ANDROID_KEY").orNull?.ifEmpty { null }?.let { key ->
            create("release") {
                storeFile = file(key)
                storePassword = passwordOfKey()
                keyAlias = "waft"
                keyPassword = storePassword
            }
        }
    }

    buildTypes {
        debug {
            applicationIdSuffix = ".debug"
            buildConfigField("boolean", "HAS_DEMO", "true")
        }
        release {
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(getDefaultProguardFile("proguard-android-optimize.txt"), "proguard-rules.pro")
            signingConfig = signingConfigs.findByName("release")
        }
        // The release with the fictional mailbox in it, for measure/. With -Preadable its names stay as they are
        // written here, which the profile (src/main/baselineProfiles) needs.
        create("measured") {
            initWith(getByName("release"))
            applicationIdSuffix = ".measured"
            signingConfig = signingConfigs.getByName("debug")
            isProfileable = true
            buildConfigField("boolean", "HAS_DEMO", "true")
            if (providers.gradleProperty("readable").isPresent) {
                isMinifyEnabled = false
                isShrinkResources = false
            }
        }
    }

    buildFeatures {
        compose = true
        buildConfig = true
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_21
        targetCompatibility = JavaVersion.VERSION_21
    }

    androidResources {
        // The languages of res/values-*, and what Compose calls them. Its other eighty are left out.
        localeFilters += listOf("en", "zh", "zh-rCN", "b+zh+Hant", "zh-rTW", "zh-rHK", "ja", "es", "es-rUS", "fr", "fr-rCA")
    }

    packaging {
        // The mail code is three quarters of the package. Compressed, the download from the website is 14 MB instead of
        // 23.5, and well below the 25 MiB that Cloudflare takes; the phone unpacks it once, when it installs the app.
        jniLibs.useLegacyPackaging = true
        resources.excludes += listOf("/META-INF/{AL2.0,LGPL2.1}", "/META-INF/*.version", "/kotlin/**", "DebugProbesKt.bin", "/META-INF/*.kotlin_module")
    }

    // The rules are tested on the computer; what they touch of Android does nothing there.
    testOptions.unitTests.isReturnDefaultValues = true
}

kotlin {
    compilerOptions {
        jvmTarget = JvmTarget.JVM_21
        freeCompilerArgs.addAll("-opt-in=androidx.compose.foundation.ExperimentalFoundationApi", "-opt-in=androidx.compose.foundation.layout.ExperimentalLayoutApi", "-opt-in=kotlinx.coroutines.ExperimentalCoroutinesApi")
    }
}

composeCompiler {
    stabilityConfigurationFiles.add(layout.projectDirectory.file("compose-stability.conf"))
    if (providers.gradleProperty("composeReports").isPresent) reportsDestination = layout.buildDirectory.dir("compose-reports")
}

dependencies {
    implementation(platform(libs.compose.bom))
    implementation(libs.compose.ui)
    implementation(libs.compose.foundation)
    implementation(libs.compose.animation)
    implementation(libs.activity.compose)
    implementation(libs.core)
    implementation(libs.window)
    implementation(libs.profileinstaller)
    implementation(libs.serialization.json)
    implementation(libs.coroutines.android)

    testImplementation(libs.junit)
}

// What the app shares with the iPhone's: the mail code, and the page a letter is drawn on.

/** Builds the mail code (bridge/) for one variant. Cargo knows by itself what changed. */
abstract class BuildCore : DefaultTask() {
    @get:Input abstract val profile: Property<String>
    @get:Input abstract val clients: MapProperty<String, String>
    @get:Internal abstract val script: RegularFileProperty
    @get:OutputDirectory abstract val folder: DirectoryProperty
    @get:Inject abstract val exec: ExecOperations

    @TaskAction fun build() {
        exec.exec {
            environment(clients.get())
            commandLine(script.get().asFile.path, profile.get(), folder.get().asFile.path)
        }
    }
}

/** The scripts and the style sheet of a mail body, and the mail code's messages in the other languages. */
abstract class ShareAssets : DefaultTask() {
    @get:InputFiles @get:PathSensitive(PathSensitivity.NAME_ONLY) abstract val page: ConfigurableFileCollection
    @get:InputFile @get:PathSensitive(PathSensitivity.NONE) abstract val messages: RegularFileProperty
    @get:OutputDirectory abstract val folder: DirectoryProperty

    @TaskAction fun share() {
        val folder = folder.get().asFile.apply { deleteRecursively() }
        page.forEach { it.copyTo(folder.resolve("mail/${it.name}")) }
        val catalog = groovy.json.JsonSlurper().parse(messages.get().asFile) as Map<*, *>
        val languages = sortedMapOf<String, MutableMap<String, String>>()
        for ((words, entry) in catalog["strings"] as Map<*, *>) {
            for ((language, form) in (entry as Map<*, *>)["localizations"] as Map<*, *>? ?: continue) {
                val text = ((form as Map<*, *>)["stringUnit"] as Map<*, *>?)?.get("value") as String? ?: continue
                languages.getOrPut(language as String) { sortedMapOf() }[words as String] = text
            }
        }
        for ((language, texts) in languages) {
            folder.resolve("messages/$language.json").apply { parentFile.mkdirs() }.writeText(groovy.json.JsonOutput.toJson(texts))
        }
    }
}

/** From the keychain of this Mac, or from where the place of the key is written as well. */
fun passwordOfKey(): String = providers.gradleProperty("WAFT_ANDROID_KEY_PASSWORD").orNull
    ?: providers.exec { commandLine("security", "find-generic-password", "-s", "Waft Android signing key", "-w") }.standardOutput.asText.get().trim()

/**
 * What Microsoft and Google know this app by. It comes from local.properties, which Git leaves alone, or from the
 * environment. Without it, nobody can sign in on their web pages.
 */
fun clientIds(): Map<String, String> {
    val local = Properties()
    providers.fileContents(rootProject.layout.projectDirectory.file("local.properties")).asText.orNull?.reader()?.use(local::load)
    return listOf("WAFT_OUTLOOK_CLIENT_ID", "WAFT_GMAIL_CLIENT_ID").mapNotNull { name ->
        (local.getProperty(name) ?: providers.environmentVariable(name).orNull)?.trim()?.ifEmpty { null }?.let { name to it }
    }.toMap()
}

androidComponents {
    val ios = layout.projectDirectory.dir("../../ios")
    val assets = tasks.register<ShareAssets>("shareAssets") {
        page.from(ios.dir("Shared/Mail").asFileTree.matching { include("mail-*.js", "mail-*.css") })
        messages = ios.file("Resources/Core.xcstrings")
    }
    onVariants { variant ->
        val name = variant.name.replaceFirstChar { it.uppercase() }
        val core = tasks.register<BuildCore>("buildCore$name") {
            profile = when (variant.buildType) {
                "debug" -> "debug"
                "release" -> "release"
                else -> "measured"
            }
            clients = clientIds()
            script = layout.projectDirectory.file("../scripts/build-core.sh")
            outputs.upToDateWhen { false }
        }
        variant.sources.jniLibs?.addGeneratedSourceDirectory(core, BuildCore::folder)
        variant.sources.assets?.addGeneratedSourceDirectory(assets, ShareAssets::folder)
    }
}
