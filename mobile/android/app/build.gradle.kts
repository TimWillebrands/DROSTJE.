plugins {
    id("com.android.application")
}

abstract class LauncherIconLayers : DefaultTask() {
    @get:InputFile
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val foreground: RegularFileProperty

    @get:InputFile
    @get:PathSensitive(PathSensitivity.RELATIVE)
    abstract val background: RegularFileProperty

    @get:OutputDirectory
    abstract val outputDirectory: DirectoryProperty

    @TaskAction
    fun generate() {
        val drawables = outputDirectory.dir("drawable-nodpi").get().asFile
        drawables.mkdirs()
        foreground.get().asFile.copyTo(drawables.resolve("ic_launcher_layer_foreground.png"), overwrite = true)
        background.get().asFile.copyTo(drawables.resolve("ic_launcher_layer_background.png"), overwrite = true)
    }
}

androidComponents.onVariants { variant ->
    val assets = rootProject.layout.projectDirectory.dir("../../assets")
    val icon = tasks.register<LauncherIconLayers>("${variant.name}LauncherIconLayers") {
        foreground.set(assets.file("drostje-launcher-foreground.png"))
        background.set(assets.file("drostje-launcher-background.png"))
    }
    variant.sources.res?.addGeneratedSourceDirectory(icon, LauncherIconLayers::outputDirectory)
}

android {
    namespace = "app.drostje.phone"
    compileSdk = 36

    defaultConfig {
        applicationId = "app.drostje.phone"
        minSdk = 30
        targetSdk = 36
        versionCode = providers.environmentVariable("ANDROID_VERSION_CODE").orElse("1").get().toInt()
        versionName = providers.environmentVariable("ANDROID_VERSION_NAME").orElse("0.1.0").get()
        ndk {
            abiFilters += listOf("arm64-v8a")
        }
        manifestPlaceholders["nativeLibraryName"] = "drostje_mobile"
    }

    buildTypes {
        release {
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        jniLibs {
            useLegacyPackaging = true
        }
    }
}

dependencies {
    implementation("androidx.activity:activity:1.10.1")
    implementation("androidx.camera:camera-camera2:1.4.2")
    implementation("androidx.camera:camera-lifecycle:1.4.2")
    implementation("androidx.camera:camera-view:1.4.2")
}
