package dev.ferrite.api.server;

import com.google.gson.JsonObject;

/** Runs the server's own commands. */
public final class FerriteConsole {

    private FerriteConsole() {}

    /** Has the server run a command as its console; whether it took it. */
    public static boolean run(String command) {
        JsonObject request = new JsonObject();
        request.addProperty("command", command);
        return accepted(() -> dev.ferrite.host.Bootstrap.consoleCommand(request.toString()));
    }

    /** Has the server run a command as that player; whether it took it. */
    public static boolean runAs(java.util.UUID player, String command) {
        JsonObject request = new JsonObject();
        request.addProperty("player_uuid", player.toString());
        request.addProperty("command", command);
        return accepted(() -> dev.ferrite.host.Bootstrap.playerPerformCommand(request.toString()));
    }

    private static boolean accepted(java.util.function.Supplier<String> call) {
        try {
            String answer = call.get();
            return answer != null && answer.contains("\"ok\":true");
        } catch (LinkageError noServer) {
            // Tests of the Java side alone have no server.
            return false;
        }
    }
}
