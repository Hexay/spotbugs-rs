import java.io.BufferedReader;
import java.io.InputStreamReader;
import java.nio.charset.StandardCharsets;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import java.util.regex.PatternSyntaxException;

/** For lines of flags, pattern and text, between tabs and as hexadecimal UTF-16: every match. */
public class RegexMatches {
    public static void main(String[] args) throws Exception {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in, StandardCharsets.UTF_8));
        StringBuilder out = new StringBuilder();
        for (String line; (line = in.readLine()) != null;) {
            String[] parts = line.split("\t", -1);
            out.append(describe(Integer.parseInt(parts[0]), decode(parts[1]), decode(parts[2]))).append('\n');
        }
        System.out.print(out);
    }

    private static String describe(int flags, String regex, String text) {
        Pattern pattern;
        try {
            pattern = Pattern.compile(regex, flags);
        } catch (PatternSyntaxException e) {
            return "invalid";
        }
        StringBuilder out = new StringBuilder();
        Matcher matcher = pattern.matcher(text);
        out.append(matcher.matches() ? "m" + groups(matcher) : "-");
        matcher = pattern.matcher(text);
        out.append(matcher.lookingAt() ? " l" + groups(matcher) : " -");
        matcher = pattern.matcher(text);
        while (matcher.find()) {
            out.append(" f").append(groups(matcher));
        }
        return out.toString();
    }

    private static String groups(Matcher matcher) {
        StringBuilder out = new StringBuilder();
        for (int i = 0; i <= matcher.groupCount(); i++) {
            out.append('[').append(matcher.start(i)).append(',').append(matcher.end(i)).append(']');
        }
        return out.toString();
    }

    private static String decode(String hex) {
        StringBuilder out = new StringBuilder();
        for (int i = 0; i < hex.length(); i += 4) {
            out.append((char) Integer.parseInt(hex.substring(i, i + 4), 16));
        }
        return out.toString();
    }
}
