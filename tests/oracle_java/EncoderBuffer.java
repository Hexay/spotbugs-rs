import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;

/** Prints the length of the UTF-8 encoder's buffer for every line of stdin. */
public class EncoderBuffer {
    public static void main(String[] args) throws Exception {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        StringBuilder out = new StringBuilder();
        for (String line = in.readLine(); line != null; line = in.readLine()) {
            out.append(StandardCharsets.UTF_8.encode(line).array().length).append('\n');
        }
        System.out.print(out);
    }
}
