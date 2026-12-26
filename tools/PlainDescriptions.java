import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.util.TreeMap;

import edu.umd.cs.findbugs.BugPattern;
import edu.umd.cs.findbugs.DetectorFactoryCollection;
import edu.umd.cs.findbugs.util.HTML;

/**
 * Writes resources/plain_descriptions.txt: the descriptions of the bug patterns as sarif/Rule shows
 * them, converted by the original's own code, which uses the HTML parser of Swing. One pattern per
 * line: the type, a tab, and the text with escaped backslashes and line ends.
 *
 * java -Djava.awt.headless=true -cp .../lib/spotbugs.jar tools/PlainDescriptions.java FILE
 */
class PlainDescriptions {
    public static void main(String[] args) throws Exception {
        TreeMap<String, String> texts = new TreeMap<>();
        for (BugPattern pattern : DetectorFactoryCollection.instance().getBugPatterns()) {
            String text = HTML.convertHtmlSnippetToText(pattern.getDetailText().trim());
            texts.put(pattern.getType(), text == null ? "" : text.trim());
        }
        StringBuilder out = new StringBuilder();
        texts.forEach((type, text) -> out.append(type).append('\t')
                .append(text.replace("\\", "\\\\").replace("\n", "\\n").replace("\r", "\\r"))
                .append('\n'));
        Files.write(Path.of(args[0]), out.toString().getBytes(StandardCharsets.UTF_8));
    }
}
