/** Prints runs of code points with equal properties, as in resources/characters.txt, and then the changes of case. */
public class Characters {
    public static void main(String[] args) {
        StringBuilder out = new StringBuilder();
        int previous = -1;
        for (int c = 0; c <= Character.MAX_CODE_POINT; c++) {
            int entry = Character.getType(c) << 7 | bit(Character.isLowerCase(c), 0)
                    | bit(Character.isUpperCase(c), 1) | bit(Character.isAlphabetic(c), 2)
                    | bit(Character.isIdeographic(c), 3) | bit(Character.isMirrored(c), 4)
                    | bit(Character.isUnicodeIdentifierStart(c), 5)
                    | bit(Character.isUnicodeIdentifierPart(c), 6);
            if (entry != previous) {
                out.append(Integer.toHexString(c)).append(' ').append(Integer.toHexString(entry)).append('\n');
            }
            previous = entry;
        }
        out.append('\n');
        for (int c = 0; c <= Character.MAX_CODE_POINT; c++) {
            int upper = Character.toUpperCase(c);
            int lower = Character.toLowerCase(c);
            if (upper != c || lower != c) {
                out.append(c).append(' ').append(upper).append(' ').append(lower).append('\n');
            }
        }
        System.out.print(out);
    }

    private static int bit(boolean isSet, int shift) {
        return isSet ? 1 << shift : 0;
    }
}
