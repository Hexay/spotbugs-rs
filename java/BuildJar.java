import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.math.BigInteger;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.security.MessageDigest;
import java.util.Arrays;
import java.util.List;
import java.util.zip.ZipEntry;
import java.util.zip.ZipFile;
import java.util.zip.ZipOutputStream;

import org.objectweb.asm.ClassReader;
import org.objectweb.asm.ClassVisitor;
import org.objectweb.asm.ClassWriter;
import org.objectweb.asm.Label;
import org.objectweb.asm.MethodVisitor;
import org.objectweb.asm.Opcodes;
import org.objectweb.asm.Type;

/**
 * Copies spotbugs.jar with the port in it, see tools/build-jar.sh. Everything else stays as it is,
 * the line numbers of the changed main methods too.
 * Arguments: the jar, the directory with NativePort, the new jar, then <system>=<executable>...
 */
public class BuildJar {
    private static final String PACKAGE = "edu/umd/cs/findbugs/";
    private static final List<String> CHANGED = Arrays.asList(PACKAGE + "LaunchAppropriateUI.class",
            PACKAGE + "FindBugs2.class");

    public static void main(String[] args) throws Exception {
        Path target = Path.of(args[2]);
        Path partial = Path.of(args[2] + ".partial");
        try (ZipFile jar = new ZipFile(args[0]);
                ZipOutputStream out = new ZipOutputStream(Files.newOutputStream(partial))) {
            for (ZipEntry entry : (Iterable<ZipEntry>) jar.stream().map(ZipEntry.class::cast)::iterator) {
                try (InputStream in = jar.getInputStream(entry)) {
                    byte[] data = in.readAllBytes();
                    add(out, entry.getName(), CHANGED.contains(entry.getName()) ? changed(data) : data, entry);
                }
            }
            String hook = PACKAGE + "NativePort.class";
            add(out, hook, Files.readAllBytes(Path.of(args[1], hook)), null);
            for (String argument : Arrays.asList(args).subList(3, args.length)) {
                String[] parts = argument.split("=", 2);
                addExecutable(out, parts[0], Path.of(parts[1]));
            }
        }
        Files.move(partial, target, StandardCopyOption.REPLACE_EXISTING);
    }

    private static void addExecutable(ZipOutputStream out, String system, Path executable) throws Exception {
        byte[] data = Files.readAllBytes(executable);
        byte[] hash = MessageDigest.getInstance("SHA-256").digest(data);
        String directory = "spotbugs-rs/" + system + "/";
        add(out, directory + executable.getFileName(), data, null);
        add(out, directory + "sha256", String.format("%064x", new BigInteger(1, hash)).getBytes(), null);
    }

    private static void add(ZipOutputStream out, String name, byte[] data, ZipEntry old) throws IOException {
        ZipEntry entry = new ZipEntry(name);
        if (old != null) {
            entry.setTime(old.getTime());
        }
        out.putNextEntry(entry);
        ((OutputStream) out).write(data);
        out.closeEntry();
    }

    /** Puts {@code if (NativePort.ran(args, ThisClass.class)) return;} before the main method. */
    private static byte[] changed(byte[] data) {
        ClassReader reader = new ClassReader(data);
        ClassWriter writer = new ClassWriter(reader, ClassWriter.COMPUTE_MAXS);
        reader.accept(new ClassVisitor(Opcodes.ASM9, writer) {
            @Override
            public MethodVisitor visitMethod(int access, String name, String descriptor, String signature,
                    String[] exceptions) {
                MethodVisitor code = super.visitMethod(access, name, descriptor, signature, exceptions);
                if (!name.equals("main") || !descriptor.equals("([Ljava/lang/String;)V")) {
                    return code;
                }
                return new MethodVisitor(Opcodes.ASM9, code) {
                    @Override
                    public void visitCode() {
                        super.visitCode();
                        Label original = new Label();
                        super.visitVarInsn(Opcodes.ALOAD, 0);
                        super.visitLdcInsn(Type.getObjectType(reader.getClassName()));
                        super.visitMethodInsn(Opcodes.INVOKESTATIC, PACKAGE + "NativePort", "ran",
                                "([Ljava/lang/String;Ljava/lang/Class;)Z", false);
                        super.visitJumpInsn(Opcodes.IFEQ, original);
                        super.visitInsn(Opcodes.RETURN);
                        super.visitLabel(original);
                        super.visitFrame(Opcodes.F_SAME, 0, null, 0, null);
                        // Otherwise a frame at the first instruction would be a second one here.
                        super.visitInsn(Opcodes.NOP);
                    }
                };
            }
        }, 0);
        return writer.toByteArray();
    }
}
