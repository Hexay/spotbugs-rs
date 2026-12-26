import java.io.BufferedReader;
import java.io.InputStreamReader;

/** Prints the number for every line of stdin, which has "f" or "d" and its bits in hexadecimal. */
public class NumberText {
    public static void main(String[] args) throws Exception {
        BufferedReader in = new BufferedReader(new InputStreamReader(System.in));
        StringBuilder out = new StringBuilder();
        for (String line = in.readLine(); line != null; line = in.readLine()) {
            long bits = Long.parseUnsignedLong(line.substring(1), 16);
            out.append(line.charAt(0) == 'f'
                    ? Float.toString(Float.intBitsToFloat((int) bits))
                    : Double.toString(Double.longBitsToDouble(bits)));
            out.append('\n');
        }
        System.out.print(out);
    }
}
