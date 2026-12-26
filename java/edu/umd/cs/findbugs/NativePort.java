package edu.umd.cs.findbugs;

import java.awt.GraphicsEnvironment;
import java.io.ByteArrayInputStream;
import java.io.File;
import java.io.IOException;
import java.io.InputStream;
import java.lang.management.ManagementFactory;
import java.net.URL;
import java.nio.charset.StandardCharsets;
import java.nio.file.Files;
import java.nio.file.Path;
import java.nio.file.StandardCopyOption;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.List;
import java.util.Locale;
import java.util.Properties;

/**
 * Hands a run of SpotBugs to the Rust port. tools/build-jar.sh adds a call of {@link #ran} to the
 * main methods of LaunchAppropriateUI and FindBugs2, which go on in Java if it returns false.
 *
 * <p>System properties: {@code spotbugs.rs=false} always uses Java, {@code spotbugs.rs.executable}
 * is another executable than the one in the jar, {@code spotbugs.rs.verbose=true} tells which one
 * did the work.
 */
public final class NativePort {
    /** The port ends with it, before it prints anything, if only the original can do this. */
    private static final int REFUSED = 113;
    private static final String RESOURCE = "/spotbugs-rs/";
    private static final List<String> OF_THE_JVM = Arrays.asList("java.", "jdk.", "sun.", "os.", "user.", "file.",
            "path.", "line.", "awt.", "spotbugs.rs");

    private static boolean isAsked;

    private NativePort() {
    }

    /** Whether the port has done the work. */
    public static boolean ran(String[] args, Class<?> main) throws InterruptedException {
        // LaunchAppropriateUI calls FindBugs2.
        if (isAsked) {
            return false;
        }
        isAsked = true;
        String reason = reasonForJava(args, main);
        if (reason == null) {
            try {
                int code = run(args, main);
                if (code != REFUSED) {
                    tell("the port");
                    if (code != 0) {
                        System.exit(code);
                    }
                    return true;
                }
                reason = "the port cannot do this";
            } catch (IOException e) {
                reason = "the port cannot be started: " + e;
            }
        }
        tell("Java, because " + reason);
        return false;
    }

    private static void tell(String worker) {
        if (Boolean.getBoolean("spotbugs.rs.verbose")) {
            System.err.println("spotbugs-rs: run by " + worker);
        }
    }

    private static String reasonForJava(String[] args, Class<?> main) {
        if ("false".equals(System.getProperty("spotbugs.rs"))) {
            return "spotbugs.rs is false";
        }
        StackTraceElement[] stack = Thread.currentThread().getStackTrace();
        if (!stack[stack.length - 1].getClassName().equals(main.getName())) {
            return "another program calls SpotBugs";
        }
        if (!"en".equals(Locale.getDefault().getLanguage())) {
            return "the language is not English";
        }
        // The JVM sets the property itself as soon as anybody asks for the time zone.
        if (ManagementFactory.getRuntimeMXBean().getInputArguments().stream()
                .anyMatch(option -> option.startsWith("-Duser.timezone="))) {
            return "a time zone is set";
        }
        if (!System.getProperty("file.encoding", "").equals(System.getProperty("sun.jnu.encoding"))
                && Arrays.stream(args).noneMatch(NativePort::namesReport)) {
            return "the encoding is not that of the system";
        }
        return hasPlugins(args) ? "there are plugins" : null;
    }

    /** Reports in files are always in UTF-8. */
    private static boolean namesReport(String arg) {
        return arg.startsWith("-output") || arg.startsWith("-") && arg.contains("=");
    }

    private static boolean hasPlugins(String[] args) {
        if (Arrays.asList(args).contains("-home")) {
            return true;
        }
        List<File> homes = new ArrayList<>();
        for (String name : new String[] { "spotbugs.home", "findbugs.home" }) {
            homes.add(new File(System.getProperty(name, "missing")));
        }
        homes.add(new File(System.getProperty("user.home", "missing"), ".findbugs"));
        // DetectorFactoryCollection.inferSpotBugsHome
        for (String entry : System.getProperty("java.class.path").split(File.pathSeparator)) {
            File directory = new File(entry).getAbsoluteFile().getParentFile();
            if (directory != null && directory.getName().equals("lib")) {
                homes.add(directory.getParentFile());
            }
        }
        for (File home : homes) {
            for (String directory : new String[] { "plugin", "optionalPlugin" }) {
                String[] jars = new File(home, directory).list((dir, name) -> name.endsWith(".jar"));
                if (jars != null && jars.length > 0) {
                    return true;
                }
            }
        }
        try {
            List<URL> descriptors = Collections.list(NativePort.class.getClassLoader().getResources("findbugs.xml"));
            return descriptors.size() != 1;
        } catch (IOException e) {
            return true;
        }
    }

    private static int run(String[] args, Class<?> main) throws IOException, InterruptedException {
        Path executable = executable();
        Path request = Files.createTempFile("spotbugs-rs", ".request");
        Path input = null;
        try {
            Files.write(request, String.join("\0", request(args, main)).getBytes(StandardCharsets.UTF_8));
            ProcessBuilder builder = new ProcessBuilder(executable.toString(), "--run-by-java", request.toString());
            builder.environment().put("JAVA_HOME", System.getProperty("java.home"));
            builder.inheritIO();
            if (Arrays.asList(args).contains("-xargs") || Arrays.asList(args).contains("-auxclasspathFromInput")) {
                // The original needs it as well if the port refuses.
                byte[] data = System.in.readAllBytes();
                System.setIn(new ByteArrayInputStream(data));
                input = Files.createTempFile("spotbugs-rs", ".input");
                Files.write(input, data);
                builder.redirectInput(input.toFile());
            }
            Process process = builder.start();
            Runtime.getRuntime().addShutdownHook(new Thread(process::destroy));
            return process.waitFor();
        } finally {
            Files.deleteIfExists(request);
            if (input != null) {
                Files.deleteIfExists(input);
            }
        }
    }

    /** The jar, the class with the main method, the number of properties, these, the arguments. */
    private static List<String> request(String[] args, Class<?> main) throws IOException {
        URL jar = NativePort.class.getProtectionDomain().getCodeSource().getLocation();
        List<String> request = new ArrayList<>(Arrays.asList(new File(jar.getPath().replace("%20", " ")).getPath(),
                main.getSimpleName()));
        Properties properties = System.getProperties();
        List<String> passed = new ArrayList<>();
        for (String name : properties.stringPropertyNames()) {
            if (name.equals("java.awt.headless") || OF_THE_JVM.stream().noneMatch(name::startsWith)) {
                passed.add(name + "=" + properties.getProperty(name));
            }
        }
        boolean namesText = args.length > 0 && args[0].equals("-textui");
        if (main == LaunchAppropriateUI.class && !namesText && GraphicsEnvironment.isHeadless()) {
            passed.add("java.awt.headless=true");
        }
        request.add(Integer.toString(passed.size()));
        request.addAll(passed);
        request.addAll(Arrays.asList(args));
        return request;
    }

    /** Kept in the home directory, in a directory named after the content. */
    private static Path executable() throws IOException {
        String given = System.getProperty("spotbugs.rs.executable");
        if (given != null) {
            return Path.of(given);
        }
        boolean isWindows = System.getProperty("os.name").startsWith("Windows");
        String system = isWindows ? "windows" : System.getProperty("os.name").toLowerCase(Locale.ROOT);
        String directory = RESOURCE + system + "-" + System.getProperty("os.arch") + "/";
        String name = isWindows ? "spotbugs.exe" : "spotbugs";
        String hash;
        try (InputStream in = NativePort.class.getResourceAsStream(directory + "sha256")) {
            if (in == null) {
                throw new IOException("the jar has no executable for " + directory);
            }
            hash = new String(in.readAllBytes(), StandardCharsets.US_ASCII);
        }
        Path target = Path.of(System.getProperty("user.home"), ".spotbugs-rs", hash, name);
        if (!Files.exists(target)) {
            Files.createDirectories(target.getParent());
            Path partial = Files.createTempFile(target.getParent(), "partial", ".exe");
            try (InputStream in = NativePort.class.getResourceAsStream(directory + name)) {
                Files.copy(in, partial, StandardCopyOption.REPLACE_EXISTING);
            }
            partial.toFile().setExecutable(true);
            try {
                Files.move(partial, target, StandardCopyOption.ATOMIC_MOVE);
            } catch (IOException e) {
                // Another run was faster.
                Files.deleteIfExists(partial);
                if (!Files.exists(target)) {
                    throw e;
                }
            }
        }
        return target;
    }
}
