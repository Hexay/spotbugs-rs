package validators;

import java.lang.annotation.Annotation;
import java.lang.annotation.Retention;
import java.lang.annotation.RetentionPolicy;
import java.util.Arrays;
import java.util.HashMap;
import java.util.HashSet;
import java.util.List;
import java.util.Map;
import java.util.Set;
import java.util.regex.Matcher;
import java.util.regex.Pattern;
import javax.annotation.meta.TypeQualifier;
import javax.annotation.meta.TypeQualifierValidator;
import javax.annotation.meta.When;

/** Type qualifiers whose validators use much of the language. */
class Qualifiers {
    static When when(boolean isValid) {
        return isValid ? When.ALWAYS : When.NEVER;
    }
}

abstract class TextValidator<A extends Annotation> implements TypeQualifierValidator<A> {
    protected int calls;

    abstract boolean accepts(A annotation, String text);

    @Override
    public When forConstantValue(A annotation, Object value) {
        calls++;
        return value instanceof String ? Qualifiers.when(accepts(annotation, (String) value)) : When.UNKNOWN;
    }
}

@TypeQualifier(applicableTo = String.class)
@Retention(RetentionPolicy.RUNTIME)
@interface HasPrefix {
    String value();

    When when() default When.ALWAYS;

    class Checker extends TextValidator<HasPrefix> {
        @Override
        boolean accepts(HasPrefix annotation, String text) {
            return text.startsWith(annotation.value()) && !text.equals(annotation.value() + "!");
        }
    }
}

@TypeQualifier(applicableTo = Number.class)
@Retention(RetentionPolicy.RUNTIME)
@interface MultipleOf {
    int value();

    When when() default When.ALWAYS;

    class Checker implements TypeQualifierValidator<MultipleOf> {
        @Override
        public When forConstantValue(MultipleOf annotation, Object value) {
            if (!(value instanceof Number)) {
                return When.NEVER;
            }
            // Fails if the annotation has a zero.
            if (value instanceof Double || value instanceof Float) {
                double number = ((Number) value).doubleValue();
                return Qualifiers.when(number % annotation.value() == 0);
            }
            return Qualifiers.when(((Number) value).longValue() % annotation.value() == 0);
        }
    }
}

@TypeQualifier(applicableTo = String.class)
@Retention(RetentionPolicy.RUNTIME)
@interface Matching {
    String value();

    When when() default When.ALWAYS;

    class Checker implements TypeQualifierValidator<Matching> {
        private final Map<String, Pattern> patterns = new HashMap<>();

        @Override
        public When forConstantValue(Matching annotation, Object value) {
            Pattern pattern = patterns.computeIfAbsent(annotation.value(), Pattern::compile);
            return Qualifiers.when(pattern.matcher((String) value).matches());
        }
    }
}

@TypeQualifier(applicableTo = String.class)
@Retention(RetentionPolicy.RUNTIME)
@interface IsoDate {
    class Checker implements TypeQualifierValidator<IsoDate> {
        private static final Pattern DATE = Pattern.compile("(?<year>\\d{4})-(\\d\\d)-(\\d\\d)");
        private static final int[] DAYS = {31, 29, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31};

        @Override
        public When forConstantValue(IsoDate annotation, Object value) {
            try {
                Matcher matcher = DATE.matcher((String) value);
                if (!matcher.matches()) {
                    return When.NEVER;
                }
                int year = Integer.parseInt(matcher.group("year"));
                int day = Integer.parseInt(matcher.group(3));
                boolean isLeap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
                int month = Integer.parseInt(matcher.group(2));
                int last = month == 2 && !isLeap ? 28 : DAYS[month - 1];
                return Qualifiers.when(day >= 1 && day <= last);
            } catch (ArrayIndexOutOfBoundsException e) {
                return e.getMessage().contains("out of bounds for length 12") ? When.NEVER : When.MAYBE;
            }
        }
    }
}

@TypeQualifier(applicableTo = String.class)
@Retention(RetentionPolicy.RUNTIME)
@interface Keyword {
    enum Kind { TYPE, FLOW, OTHER }

    class Checker implements TypeQualifierValidator<Keyword> {
        private static final Set<String> TYPES = new HashSet<>(Arrays.asList("int", "long", "char"));

        static Kind kindOf(String text) {
            switch (text) {
                case "if":
                case "while":
                    return Kind.FLOW;
                default:
                    return TYPES.contains(text) ? Kind.TYPE : Kind.OTHER;
            }
        }

        @Override
        public When forConstantValue(Keyword annotation, Object value) {
            if (value == null) {
                return When.MAYBE;
            }
            switch (kindOf(value.toString().trim().toLowerCase())) {
                case TYPE:
                    return When.ALWAYS;
                case FLOW:
                    return Kind.valueOf("FLOW").ordinal() == 1 ? When.ALWAYS : When.UNKNOWN;
                default:
                    return When.NEVER;
            }
        }
    }
}

@TypeQualifier(applicableTo = Object.class)
@Retention(RetentionPolicy.RUNTIME)
@interface Palindrome {
    class Checker implements TypeQualifierValidator<Palindrome> {
        @Override
        public When forConstantValue(Palindrome annotation, Object value) {
            String text = String.valueOf(value);
            StringBuilder letters = new StringBuilder();
            for (char ch : text.toCharArray()) {
                if (Character.isLetterOrDigit(ch)) {
                    letters.append(Character.toLowerCase(ch));
                }
            }
            List<String> both = Arrays.asList(letters.toString(), letters.reverse().toString());
            return Qualifiers.when(both.get(0).equals(both.get(1)));
        }
    }
}

@TypeQualifier(applicableTo = String.class)
@Retention(RetentionPolicy.RUNTIME)
@interface Failing {
    String value() default "";

    class Checker implements TypeQualifierValidator<Failing> {
        @Override
        public When forConstantValue(Failing annotation, Object value) {
            return check(value);
        }

        private static When check(Object value) {
            if (value == null) {
                throw new IllegalStateException();
            }
            throw new IllegalArgumentException("bad: " + value + '/' + 1 + 2L + 1.5 + true,
                    new IllegalStateException("cause"));
        }
    }
}

@TypeQualifier(applicableTo = Object.class)
@Retention(RetentionPolicy.RUNTIME)
@interface TextOnly {
    class Checker implements TypeQualifierValidator<TextOnly> {
        @Override
        public When forConstantValue(TextOnly annotation, Object value) {
            return Qualifiers.when(((String) value).isEmpty());
        }
    }
}

@TypeQualifier(applicableTo = String.class)
@Retention(RetentionPolicy.RUNTIME)
@interface Curious {
    String value() default "";

    int size() default 3;

    class Checker implements TypeQualifierValidator<Curious> {
        @Override
        public When forConstantValue(Curious annotation, Object value) {
            return "text".equals(value) ? When.valueOf(annotation.toString()) : Qualifiers.when(annotation.size() == 3);
        }
    }
}

@TypeQualifier(applicableTo = String.class)
@Retention(RetentionPolicy.RUNTIME)
@interface BrokenClass {
    class Checker implements TypeQualifierValidator<BrokenClass> {
        private static final int SIZE = Integer.parseInt("many");

        @Override
        public When forConstantValue(BrokenClass annotation, Object value) {
            return Qualifiers.when(SIZE > 1);
        }
    }
}

@TypeQualifier(applicableTo = String.class)
@Retention(RetentionPolicy.RUNTIME)
@interface BrokenConstructor {
    class Checker implements TypeQualifierValidator<BrokenConstructor> {
        public Checker() {
            throw new UnsupportedOperationException("not now");
        }

        @Override
        public When forConstantValue(BrokenConstructor annotation, Object value) {
            return When.NEVER;
        }
    }
}

@TypeQualifier(applicableTo = String.class)
@Retention(RetentionPolicy.RUNTIME)
@interface HiddenConstructor {
    class Checker implements TypeQualifierValidator<HiddenConstructor> {
        Checker() {
        }

        @Override
        public When forConstantValue(HiddenConstructor annotation, Object value) {
            return When.NEVER;
        }
    }
}
