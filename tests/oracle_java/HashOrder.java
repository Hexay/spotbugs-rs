import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.HashMap;

/** Applies commands from stdin to a real HashMap: one character, and a key for most of them. */
public class HashOrder {
    public static void main(String[] args) throws Exception {
        HashMap<String, Boolean> map = new HashMap<>();
        StringBuilder out = new StringBuilder();
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        for (String line; (line = in.readLine()) != null;) {
            String key = line.substring(1);
            switch (line.charAt(0)) {
            case '+':
                map.put(key, true);
                break;
            case '*':
                map.computeIfAbsent(key, k -> true);
                break;
            case '-':
                map.remove(key);
                break;
            case '~':
                map.keySet().removeIf(k -> k.endsWith(key));
                break;
            case '0':
                map = new HashMap<>();
                break;
            default:
                out.append(String.join(" ", map.keySet())).append('\n');
            }
        }
        System.out.print(out);
    }
}
