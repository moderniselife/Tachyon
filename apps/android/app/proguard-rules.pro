-keep class dev.tachyon.android.data.** { *; }
-keep class dev.tachyon.android.local.** { *; }
# named in the manifest's meta-data (a string, so the shrinker can't see the use)
-keep class dev.tachyon.android.cast.CastOptionsProvider { *; }
# stack traces of crashes stay readable
-keepattributes SourceFile,LineNumberTable
-renamesourcefileattribute SourceFile
