plugins {
    alias(libs.plugins.android.library)
    alias(libs.plugins.kotlin.android)
    alias(libs.plugins.kotlin.serialization)
    `maven-publish`
}

group = providers.gradleProperty("universalThemesGroup").getOrElse("io.universalthemes")
version = providers.gradleProperty("universalThemesVersion").getOrElse("0.1.0")

android {
    namespace = "io.universalthemes"
    compileSdk = 35

    defaultConfig {
        minSdk = 26
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    kotlinOptions {
        jvmTarget = "17"
    }

    publishing {
        singleVariant("release") {
            withSourcesJar()
        }
    }
}

publishing {
    publications {
        register<MavenPublication>("release") {
            artifactId = "universal-themes"
            afterEvaluate {
                from(components["release"])
            }
            pom {
                name.set("Universal Themes Android SDK")
                description.set("Independent 84-theme palette catalogue with No Way Home variants and WCAG contrast helpers.")
                url.set("https://github.com/Senior-Toasty/UniversalUpdater")
                licenses {
                    license {
                        name.set("Apache-2.0")
                        url.set("https://www.apache.org/licenses/LICENSE-2.0.txt")
                    }
                }
            }
        }
    }
}

dependencies {
    implementation(libs.kotlinx.serialization.json)
    testImplementation(libs.junit)
}
