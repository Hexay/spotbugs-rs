import java.io.ByteArrayOutputStream;
import java.util.zip.GZIPOutputStream;

/** Prints the size and the bytes of what GZIPOutputStream makes of stdin, written in parts. */
public class Gzip {
    public static void main(String[] args) throws Exception {
        byte[] data = System.in.readAllBytes();
        for (int size : new int[] { 8192, 1000, data.length }) {
            ByteArrayOutputStream bytes = new ByteArrayOutputStream();
            try (GZIPOutputStream out = new GZIPOutputStream(bytes)) {
                for (int start = 0; start < data.length; start += size) {
                    out.write(data, start, Math.min(size, data.length - start));
                }
            }
            StringBuilder hex = new StringBuilder();
            for (byte b : bytes.toByteArray()) {
                hex.append(String.format("%02x", b));
            }
            System.out.println(hex);
        }
    }
}
