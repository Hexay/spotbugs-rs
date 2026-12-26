import java.io.ByteArrayInputStream;
import java.io.IOException;
import java.io.PrintStream;
import java.io.PrintWriter;
import java.io.StringWriter;
import java.util.Arrays;
import java.util.Enumeration;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;
import org.apache.bcel.classfile.ClassParser;

public class Driver {
    public static void main(String[] args) throws IOException {
        PrintStream out = new PrintStream(System.out, false, "UTF-8");
        for (String path : args) {
            out.print("== " + path + "\n");
            try (ZipFile jar = new ZipFile(path)) {
                for (Enumeration<? extends ZipEntry> e = jar.entries(); e.hasMoreElements();) {
                    ZipEntry entry = e.nextElement();
                    if (entry.getName().endsWith(".class")) {
                        out.print(entry.getName() + ": " + check(jar.getInputStream(entry).readAllBytes(), entry.getName()));
                    }
                }
            }
        }
        out.flush();
    }

    private static String check(byte[] data, String name) {
        try {
            new ClassParser(new ByteArrayInputStream(data), name).parse();
            return "fine\n";
        } catch (Throwable t) {
            StackTraceElement[] frames = t.getStackTrace();
            int end = frames.length;
            while (!frames[end - 1].getMethodName().equals("parse")) {
                end--;
            }
            t.setStackTrace(Arrays.copyOf(frames, end));
            StringWriter trace = new StringWriter();
            t.printStackTrace(new PrintWriter(trace));
            return "io=" + (t instanceof IOException) + " " + trace.toString().replace("\r", "");
        }
    }
}
