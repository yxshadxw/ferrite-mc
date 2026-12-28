package dev.ferrite.api.internal;

import com.google.gson.JsonObject;
import dev.ferrite.api.registry.VanillaData;
import java.util.HashMap;
import java.util.List;
import java.util.Map;
import java.util.function.Consumer;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import net.kyori.adventure.text.Component;
import net.kyori.adventure.text.TranslatableComponent;
import net.kyori.adventure.text.TranslationArgument;
import net.kyori.adventure.text.flattener.ComponentFlattener;
import net.kyori.adventure.text.serializer.legacy.LegacyComponentSerializer;
import net.kyori.adventure.text.serializer.plain.PlainTextComponentSerializer;

/** Components as plain text, with the game's own texts in English. */
public final class Texts {
    private Texts() {}

    /** What stands for an argument in the game's texts. */
    private static final Pattern ARGUMENT = Pattern.compile("%(?:(\\d+)\\$)?([sd%])");
    private static final int NESTING_LIMIT = 30;

    private static final class English {
        static final Map<String, String> TEXTS = read();

        private static Map<String, String> read() {
            Map<String, String> texts = new HashMap<>();
            if (VanillaData.get().report("lang_en_us") instanceof JsonObject all) {
                all.entrySet().forEach(text -> texts.put(text.getKey(), text.getValue().getAsString()));
            }
            return texts;
        }
    }

    private static final class Flattener {
        static final ComponentFlattener ENGLISH = ComponentFlattener.basic()
                .toBuilder()
                .complexMapper(TranslatableComponent.class, Texts::translate)
                .nestingLimit(NESTING_LIMIT)
                .build();
    }

    private static void translate(TranslatableComponent component, Consumer<Component> parts) {
        String text = English.TEXTS.get(component.key());
        if (text == null) {
            text = component.fallback() == null ? component.key() : component.fallback();
        }
        List<TranslationArgument> arguments = component.arguments();
        Matcher matcher = ARGUMENT.matcher(text);
        int next = 0;
        int end = 0;
        while (matcher.find()) {
            if (matcher.start() > end) {
                parts.accept(Component.text(text.substring(end, matcher.start())));
            }
            end = matcher.end();
            if (matcher.group(2).equals("%")) {
                parts.accept(Component.text("%"));
                continue;
            }
            int which = matcher.group(1) == null ? next++ : Integer.parseInt(matcher.group(1)) - 1;
            if (which >= 0 && which < arguments.size()) {
                parts.accept(arguments.get(which).asComponent());
            }
        }
        if (end < text.length()) {
            parts.accept(Component.text(text.substring(end)));
        }
    }

    /** What {@link LegacyComponentSerializer} loads for its serializers. */
    public static final class Legacy implements LegacyComponentSerializer.Provider {
        @Override
        public LegacyComponentSerializer legacyAmpersand() {
            return LegacyComponentSerializer.builder()
                    .character(LegacyComponentSerializer.AMPERSAND_CHAR)
                    .build();
        }

        @Override
        public LegacyComponentSerializer legacySection() {
            return LegacyComponentSerializer.builder()
                    .character(LegacyComponentSerializer.SECTION_CHAR)
                    .build();
        }

        @Override
        public Consumer<LegacyComponentSerializer.Builder> legacy() {
            return builder -> builder.flattener(Flattener.ENGLISH);
        }
    }

    /** What {@link PlainTextComponentSerializer} loads for its serializers. */
    public static final class Plain implements PlainTextComponentSerializer.Provider {
        @Override
        public PlainTextComponentSerializer plainTextSimple() {
            return PlainTextComponentSerializer.builder().build();
        }

        @Override
        public Consumer<PlainTextComponentSerializer.Builder> plainText() {
            return builder -> builder.flattener(Flattener.ENGLISH);
        }
    }
}
