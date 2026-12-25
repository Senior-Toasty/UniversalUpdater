# Preserve JNI bridge class and native entry points for R8/ProGuard release builds.
-keep class io.universalupdater.bridge.JniRustBridge {
    native <methods>;
}
-keepclassmembers class io.universalupdater.bridge.JniRustBridge {
    *;
}
-keepattributes *Annotation*, Signature
-keep,includedescriptorclasses class io.universalupdater.model.** { *; }
-keep,includedescriptorclasses class io.universalupdater.bridge.** { *; }
