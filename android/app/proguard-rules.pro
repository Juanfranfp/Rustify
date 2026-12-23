# Sin ofuscar: los informes de error se leen tal cual.
-dontobfuscate

# NewPipeExtractor y el motor de JavaScript que usa para YouTube
-keep class org.schabi.newpipe.extractor.** { *; }
-keep class org.mozilla.javascript.** { *; }
-keep class org.mozilla.classfile.ClassFileWriter
-keepclassmembers class * extends com.google.protobuf.GeneratedMessageLite { <fields>; }
-dontwarn org.mozilla.javascript.**
-dontwarn javax.script.**
-dontwarn jdk.dynalink.**
-dontwarn java.beans.**
-dontwarn com.google.re2j.**
-dontwarn org.jspecify.annotations.**

# Las pruebas se ejecutan contra este mismo APK y comparten estas clases con él. Se conservan
# para probar exactamente lo que se entrega (cuesta alrededor de 1 MB).
-keep class com.juanfran.rustify.** { *; }
-keep class androidx.tracing.** { *; }
-keep class kotlin.** { *; }
-keep class androidx.concurrent.futures.** { *; }
-keep class com.google.common.util.concurrent.** { *; }
