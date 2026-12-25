# Preserve Kotlinx Serialization descriptors for Universal Themes models.
-keepattributes *Annotation*, InnerClasses
-keepclassmembers class io.universalthemes.** {
    *** Companion;
}
-keepclasseswithmembers class io.universalthemes.** {
    kotlinx.serialization.KSerializer serializer(...);
}
