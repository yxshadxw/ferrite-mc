plugins {
    java
}

group = "dev.ferrite.fixtures"
version = "1.0.0"

dependencies {
    compileOnly("io.papermc.paper:paper-api:26.3.build.227-stable")
}

java {
    toolchain {
        languageVersion = JavaLanguageVersion.of(25)
    }
}

tasks.jar {
    archiveFileName.set("world-plugin-1.0.0.jar")
}

tasks.withType<JavaCompile>().configureEach {
    options.encoding = "UTF-8"
}
