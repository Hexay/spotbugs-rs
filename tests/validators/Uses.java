package validators;

import javax.annotation.MatchesPattern;
import javax.annotation.Nonnegative;
import javax.annotation.RegEx;

/** Constants that go where type qualifiers of {@link Qualifiers} are asked for. */
class Uses {
    static void prefix(@HasPrefix("get") String name) {}

    static void multiple(@MultipleOf(3) long number) {}

    static void multipleOfNone(@MultipleOf(0) int number) {}

    static void longMultipleOfNone(@MultipleOf(0) long number) {}

    static void textOnly(@TextOnly float number) {}

    static void multipleOfFloat(@MultipleOf(2) double number) {}

    static void matching(@Matching("(a|b)*c+?") String text) {}

    static void badlyMatching(@Matching("a[b") String text) {}

    static void date(@IsoDate String text) {}

    static void keyword(@Keyword String text) {}

    static void palindrome(@Palindrome Object value) {}

    static void failing(@Failing String text) {}

    static void curious(@Curious String text) {}

    static void brokenClass(@BrokenClass String text) {}

    static void brokenConstructor(@BrokenConstructor String text) {}

    static void hiddenConstructor(@HiddenConstructor String text) {}

    static void regex(@RegEx String text) {}

    static void nonnegative(@Nonnegative int number) {}

    static void nonnegativeDouble(@Nonnegative double number) {}

    static void pattern(@MatchesPattern("a+") String text) {}

    void prefixes() {
        prefix("getName");
        prefix("setName");
        prefix("get!");
        prefix(null);
    }

    void numbers() {
        multiple(9L);
        multiple(10L);
        multiple(1L);
        multipleOfFloat(4.0);
        multipleOfFloat(5.0);
        multipleOfFloat(1.0);
    }

    void numbersOfNone() {
        multipleOfNone(5);
        multipleOfNone(70000);
        longMultipleOfNone(5L);
        longMultipleOfNone(1L);
        longMultipleOfNone(5);
    }

    void wrongTypes() {
        textOnly(12);
        textOnly(3.5f);
    }

    void patterns() {
        matching("abac");
        matching("abca");
        matching("aé");
    }

    void nullPattern() {
        matching(null);
    }

    void badPattern() {
        badlyMatching("abc");
    }

    void dates() {
        date("2024-02-29");
        date("2023-02-29");
        date("2023-13-01");
        date("today");
    }

    void keywords() {
        keyword("int");
        keyword(" WHILE ");
        keyword("other");
        keyword(null);
    }

    void palindromes() {
        palindrome("Never odd or even");
        palindrome("palindrome");
        palindrome("Été");
        palindrome(null);
        palindrome(String.class);
    }

    void failures() {
        failing("text");
        failing(null);
    }

    void curiosity() {
        curious("text");
        curious("other");
    }

    void broken() {
        brokenClass("a");
        brokenConstructor("a");
        hiddenConstructor("a");
    }

    void regexes() {
        regex("a(b|c)");
        regex("a(b");
        regex(null);
    }

    void nonnegatives() {
        nonnegative(0);
        nonnegative(-5);
        nonnegativeDouble(2.0);
        nonnegativeDouble(-2.5);
    }

    void matchesPattern() {
        pattern("aa");
    }

    @HasPrefix("is")
    String returned(boolean flag) {
        return flag ? "isEmpty" : "empty";
    }
}
