// Gradle settings for the LinkForge Android companion app.
// Versions are pinned here and in the root build.gradle.kts; both are
// restated in docs/ARCHITECTURE.md §3.4.

pluginManagement {
    repositories {
        google {
            content {
                includeGroupByRegex("com\\.android.*")
                includeGroupByRegex("com\\.google.*")
                includeGroupByRegex("androidx.*")
            }
        }
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        mavenCentral()
    }
}

rootProject.name = "linkforge-android"

// Phase 2 adds the companion application module.
include(":app")
