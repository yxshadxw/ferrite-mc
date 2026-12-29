// Test oracle: runs single records through the data fixer of a local official 26.3 server jar.
// Only used to check the Rust conversion; the server never runs this.
//
// Reads lines of `type<TAB>data version<TAB>SNBT` and prints the same line with the result added.
import com.mojang.datafixers.DSL;
import com.mojang.serialization.Dynamic;
import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.io.PrintStream;
import java.nio.charset.StandardCharsets;
import java.util.Locale;
import net.minecraft.SharedConstants;
import net.minecraft.nbt.CompoundTag;
import net.minecraft.nbt.NbtOps;
import net.minecraft.nbt.Tag;
import net.minecraft.nbt.TagParser;
import net.minecraft.util.datafix.DataFixers;
import net.minecraft.util.datafix.fixes.References;

public class FixRecords {
    static final int TARGET = 5023;

    public static void main(String[] args) throws Exception {
        PrintStream out = new PrintStream(new java.io.FileOutputStream(java.io.FileDescriptor.out),
                false, StandardCharsets.UTF_8);
        SharedConstants.tryDetectVersion();
        var fixer = DataFixers.getDataFixer();
        var in = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        for (String line; (line = in.readLine()) != null; ) {
            if (line.isBlank() || line.startsWith("#")) continue;
            String[] parts = line.split("\t", 3);
            String result;
            try {
                var type = (DSL.TypeReference) References.class
                        .getField(parts[0].toUpperCase(Locale.ROOT)).get(null);
                CompoundTag wrapped = TagParser.parseCompoundFully("{v:" + parts[2] + "}");
                Tag fixed = fixer.update(type, new Dynamic<>(NbtOps.INSTANCE, wrapped.get("v")),
                        Integer.parseInt(parts[1]), TARGET).getValue();
                result = fixed.toString();
            } catch (Throwable e) {
                result = "!" + String.valueOf(e).replaceAll("\\s+", " ");
            }
            out.println(line + "\t" + result);
        }
        out.flush();
    }
}
