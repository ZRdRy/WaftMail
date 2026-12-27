# What the mail code calls by name (core/Native.kt, core/Vault.kt) is kept by @Keep.

# Exceptions are only ever shown by their message.
-assumenosideeffects class kotlin.jvm.internal.Intrinsics {
    static void checkNotNullParameter(java.lang.Object, java.lang.String);
    static void checkNotNullExpressionValue(java.lang.Object, java.lang.String);
}
