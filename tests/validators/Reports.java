package validators;

import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.util.ArrayList;
import java.util.Arrays;
import java.util.Collections;
import java.util.Comparator;
import java.util.HashMap;
import java.util.Iterator;
import java.util.LinkedHashMap;
import java.util.List;
import java.util.Map;
import java.util.TreeMap;
import java.util.function.Function;
import java.util.function.Predicate;
import java.util.regex.Pattern;
import java.util.stream.Collectors;
import javax.annotation.meta.TypeQualifier;
import javax.annotation.meta.TypeQualifierValidator;
import javax.annotation.meta.When;

/** Its validator throws an exception whose message has the results of a computation. */
@TypeQualifier(applicableTo = String.class)
@Retention(RetentionPolicy.RUNTIME)
@interface Report {
    class Checker implements TypeQualifierValidator<Report> {
        @Override
        public When forConstantValue(Report annotation, Object value) {
            throw new IllegalStateException(Reports.report((String) value));
        }
    }
}

abstract class Shape {
    protected final String name;
    private static int made;

    Shape(String name) {
        this.name = name + ++made % 1;
    }

    abstract double area();

    @Override
    public String toString() {
        return getClass().getSimpleName() + "[" + name + "=" + area() + "]";
    }
}

class Square extends Shape {
    private final float side;

    Square(float side) {
        super("square");
        this.side = side;
    }

    @Override
    double area() {
        return side * side;
    }
}

interface Greeter {
    default String greet() {
        return "Hello, " + name();
    }

    String name();
}

class Reports {
    static String report(String section) {
        switch (section) {
            case "numbers":
                return numbers();
            case "objects":
                return objects();
            case "collections":
                return collections();
            case "texts":
                return texts();
            case "exceptions":
                return exceptions();
            case "patterns":
                return patterns();
            case "lambdas":
                return lambdas();
            default:
                return streams();
        }
    }

    private static String numbers() {
        long big = Long.MAX_VALUE;
        int small = (int) big >>> 28;
        double third = 1 / 3.0;
        StringBuilder out = new StringBuilder();
        out.append(big * 3).append(' ').append(small).append(' ').append(third).append(' ').append(1e21f);
        out.append(' ').append((byte) 200).append((short) 70000).append((char) 66).append((int) 3.99e10);
        out.append(' ').append(-7 / 2).append(-7 % 3).append(-7 >> 1).append(Math.floorMod(-7, 3));
        out.append(' ').append(Long.toHexString(-255L)).append(Integer.toBinaryString(10)).append(Integer.toString(255, 36));
        out.append(' ').append(Double.compare(0.0, -0.0)).append(Double.isNaN(0.0 / 0.0)).append(Math.max(1.5f, 2));
        out.append(' ').append(Math.sqrt(2)).append(Math.round(2.5)).append(Math.pow(2, 0.5)).append(Math.abs(-4L));
        out.append(' ').append(Integer.bitCount(255)).append(Long.numberOfTrailingZeros(8)).append(5.5 % 2);
        out.append(' ').append(Double.parseDouble("12.5e-3")).append(Integer.parseInt("-12")).append(Integer.valueOf(127) == Integer.valueOf(127));
        out.append(' ').append(Long.compare(1, 2)).append(Integer.MIN_VALUE / -1).append(1L << 65).append(Character.getNumericValue('z'));
        return out.toString();
    }

    private static String objects() {
        Shape[] shapes = {new Square(1.5f), new Square(2)};
        Greeter greeter = new Greeter() {
            @Override
            public String name() {
                return Reports.class.getName() + new int[0].getClass().getName();
            }
        };
        int[][] table = new int[2][3];
        table[1][2] = 7;
        table[0] = table[1].clone();
        table[0][2]++;
        Object text = shapes;
        return Arrays.toString(shapes) + greeter.greet() + Arrays.deepToString(table)
                + (text instanceof Object[]) + (text instanceof Shape[]) + (text instanceof String[])
                + String[].class.getSimpleName() + Map.Entry.class.getSimpleName() + When.valueOf("NEVER").compareTo(When.ALWAYS);
    }

    private static String collections() {
        Map<String, Integer> counts = new TreeMap<>();
        for (String word : "a rose is a rose is a rose".split(" ")) {
            counts.merge(word, 1, Integer::sum);
        }
        Map<Object, List<Integer>> groups = new HashMap<>();
        for (int i = 0; i < 40; i++) {
            groups.computeIfAbsent("group" + i % 7, key -> new ArrayList<>()).add(i);
        }
        List<String> names = new ArrayList<>(Arrays.asList("pear", "Apple", "fig", "banana"));
        Collections.sort(names);
        String sorted = names.toString();
        names.sort(Comparator.comparing(String::length).reversed());
        Iterator<String> iterator = names.iterator();
        iterator.next();
        iterator.remove();
        Map<String, Integer> linked = new LinkedHashMap<>(counts);
        linked.remove("rose");
        return counts + " " + groups + " " + sorted + names + linked + List.of(3, 1, 2) + names.indexOf("fig");
    }

    private static String texts() {
        String text = "  The quick, brown fox\u00e9 \ud83d\ude00 ";
        String trimmed = text.trim();
        // Only ASCII, because the port does not write stderr in the charset of the platform.
        String slow = trimmed.replace("quick", "slow");
        return trimmed.length() + slow.substring(0, 19) + slow.indexOf('\u00e9') + trimmed.indexOf("brown") + trimmed.charAt(4)
                + trimmed.substring(3, 6) + trimmed.codePointAt(trimmed.length() - 2) + trimmed.hashCode()
                + "abc".compareTo("abd") + "ABC".equalsIgnoreCase("abc") + "x".repeat(3) + trimmed.contains("fox")
                + trimmed.lastIndexOf('o') + "a-b".toUpperCase() + trimmed.isBlank() + String.valueOf(new char[] {'o', 'k'})
                + "a,b,,".split(",").length + new StringBuilder("abc").insert(1, 2.5).deleteCharAt(0).reverse()
                + "\u00c9".toLowerCase().length() + "a\tb".strip() + Character.isUpperCase('Q') + "end".endsWith("d");
    }

    private static int depth(int depth) {
        try {
            if (depth == 0) {
                throw new IllegalArgumentException("deep");
            }
            return depth(depth - 1) + 1;
        } finally {
            made += depth;
        }
    }

    private static int made;

    private static String exceptions() {
        StringBuilder out = new StringBuilder();
        Object[] things = {"text", null, new int[2], 5};
        for (int i = 0; i <= things.length; i++) {
            try {
                Object thing = things[i];
                out.append(((Integer) thing) / (thing.hashCode() - 5));
            } catch (ArithmeticException | NullPointerException e) {
                out.append(e).append(';');
            } catch (ClassCastException e) {
                out.append(e.getMessage()).append(';');
            } catch (RuntimeException e) {
                out.append(e.getClass().getName()).append(e.getMessage()).append(';');
            }
        }
        try {
            out.append(String.format("%d%%, %s and %s", 5, "text", null));
            new ArrayList<>(List.of(1)).get(3);
        } catch (IndexOutOfBoundsException e) {
            out.append(e);
        }
        try {
            depth(90);
        } catch (IllegalArgumentException e) {
            out.append(e.getMessage()).append(made);
        }
        try {
            Object[] strings = new String[1];
            strings[0] = 1;
        } catch (ArrayStoreException e) {
            out.append(e);
        }
        try {
            "abc".substring(5);
        } catch (IndexOutOfBoundsException e) {
            out.append(e);
        }
        try {
            Integer.parseInt("x1");
        } catch (NumberFormatException e) {
            out.append(e);
        }
        try {
            out.append(new int[-1].length);
        } catch (NegativeArraySizeException e) {
            out.append(e);
        }
        return out.toString();
    }

    private static String patterns() {
        Pattern words = Pattern.compile("(?<first>\\w)(\\w*)", Pattern.CASE_INSENSITIVE);
        java.util.regex.Matcher matcher = words.matcher("some words here");
        StringBuilder out = new StringBuilder();
        while (matcher.find()) {
            out.append(matcher.start()).append(matcher.group("first")).append(matcher.end(2)).append(' ');
        }
        out.append("a1b22".replaceAll("([a-z])(\\d+)", "$2$1")).append("x-y_z".matches("[a-z](?:[-_][a-z])*"));
        out.append(Arrays.toString("1, 2;3".split("[,;]\\s*"))).append(Pattern.quote("a.b")).append(words);
        out.append("aaa".replaceFirst("a", "b")).append(matcher.reset("zz").lookingAt()).append(matcher.toMatchResult().group());
        try {
            Pattern.compile("(a");
        } catch (java.util.regex.PatternSyntaxException e) {
            out.append(e.getDescription()).append(e.getIndex());
        }
        return out.toString();
    }

    private static String lambdas() {
        int offset = 3;
        Function<Integer, Integer> add = number -> number + offset;
        Predicate<String> isEmpty = String::isEmpty;
        Function<String, StringBuilder> build = StringBuilder::new;
        Comparator<String> order = Comparator.<String>naturalOrder().thenComparing(String::length);
        return add.andThen(number -> "<" + number + ">").apply(4) + isEmpty.negate().or(isEmpty).test("")
                + build.apply("ab").reverse() + order.compare("b", "a");
    }

    private static String streams() {
        return Arrays.asList("a", "b").stream().map(String::toUpperCase).collect(Collectors.joining());
    }

    static void ask(@Report String section) {}

    void askForAll() {
        ask("numbers");
        ask("objects");
        ask("collections");
        ask("texts");
        ask("exceptions");
        ask("patterns");
        ask("lambdas");
        // Not "streams", which the interpreter does not support.
    }
}
