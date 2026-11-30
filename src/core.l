; The Langsam core library (D6/D10).
;
; Embedded in the binary and loaded into the `langsam.core` namespace at
; startup. Everything here is compiled as one unit: `defmacro` installs a macro
; during compilation, so macro bodies may use only natives, special forms, and
; other already-defined macros (not library functions). Definitions are
; forward-declared with `declare` so they can reference each other freely.

; --- forward declarations ---------------------------------------------

(declare
  nil? some? boolean? integer? uint? float? string? char? symbol? keyword?
  cons? vector? map? buffer? function? number? identity min max
  -> ->> as-> doto count map filter reduce each some every concat reverse sort
  keys vals range -range -insert for -for -as-> -doto -case member?)

; --- predicates --------------------------------------------------------

(defn nil? [x] (= x nil))
(defn some? [x] (not (nil? x)))
(defn boolean? [x] (type-isa? x Boolean))
(defn integer? [x] (type-isa? x Int))
(defn uint? [x] (type-isa? x UInt))
(defn float? [x] (type-isa? x Float))
(defn string? [x] (type-isa? x String))
(defn char? [x] (type-isa? x Char))
(defn symbol? [x] (type-isa? x Symbol))
(defn keyword? [x] (type-isa? x Keyword))
(defn cons? [x] (type-isa? x Cons))
(defn vector? [x] (type-isa? x Vector))
(defn map? [x] (type-isa? x Map))
(defn buffer? [x] (type-isa? x Buffer))

; --- short-circuit operators ------------------------------------------

(defmacro and [& forms]
  (if (cdr forms)
      `(if ,(car forms) (and ,@(cdr forms)) ,(car forms))
      (if forms (car forms) true)))

(defmacro or [& forms]
  (if (cdr forms)
      (let [x (gensym "or")]
        `(let [,x ,(car forms)] (if ,x ,x (or ,@(cdr forms)))))
      (if forms (car forms) nil)))

(defn function? [x] (or (type-isa? x Function) (type-isa? x Native)))
(defn number? [x] (or (integer? x) (uint? x) (float? x)))

; --- control conveniences ---------------------------------------------

(defmacro when [test & body]
  `(if ,test (do ,@body)))

(defmacro unless [test & body]
  `(if ,test nil (do ,@body)))

(defmacro cond [& clauses]
  (if (= clauses nil)
      nil
      (if (= (cdr clauses) nil)
          (raise 'cond "cond expects test/result pairs")
          `(if ,(car clauses)
               ,(car (cdr clauses))
               (cond ,@(cdr (cdr clauses)))))))

(defmacro -case [x & clauses]
  (if (= clauses nil)
      nil
      (if (= (cdr clauses) nil)
          (car clauses)
          `(if (= ,x ,(car clauses))
               ,(car (cdr clauses))
               (-case ,x ,@(cdr (cdr clauses)))))))

(defmacro case [expr & clauses]
  (let [x (gensym "case")]
    `(let [,x ,expr] (-case ,x ,@clauses))))

; --- threading macros --------------------------------------------------

(defmacro -> [head & forms]
  (if (= forms nil)
      head
      (let [form (car forms)]
        (if (type-isa? form Cons)
            `(-> (,(car form) ,head ,@(cdr form)) ,@(cdr forms))
            `(-> (,form ,head) ,@(cdr forms))))))

(defmacro ->> [head & forms]
  (if (= forms nil)
      head
      (let [form (car forms)]
        (if (type-isa? form Cons)
            `(->> (,(car form) ,@(cdr form) ,head) ,@(cdr forms))
            `(->> (,form ,head) ,@(cdr forms))))))

(defmacro -as-> [name & forms]
  (if (= forms nil)
      name
      `(let [,name ,(car forms)] (-as-> ,name ,@(cdr forms)))))

(defmacro as-> [expr name & forms]
  `(let [,name ,expr] (-as-> ,name ,@forms)))

(defmacro -doto [x & forms]
  (if (= forms nil)
      nil
      (let [form (car forms)]
        (if (type-isa? form Cons)
            `(do (,(car form) ,x ,@(cdr form)) (-doto ,x ,@(cdr forms)))
            `(do (,form ,x) (-doto ,x ,@(cdr forms)))))))

(defmacro doto [expr & forms]
  (let [x (gensym "doto")]
    `(let [,x ,expr] (-doto ,x ,@forms) ,x)))

; --- numeric helpers ---------------------------------------------------

(defn identity [x] x)

(defn min [a & more]
  (if (nil? more)
      a
      (let [b (car more)]
        (if (< b a)
            (apply min b (cdr more))
            (apply min a (cdr more))))))

(defn max [a & more]
  (if (nil? more)
      a
      (let [b (car more)]
        (if (> b a)
            (apply max b (cdr more))
            (apply max a (cdr more))))))

; --- collections -------------------------------------------------------

(defn count [coll] (len coll))

(defn map [f coll]
  (let [result nil
        it (iter coll)]
    (while it
      (set! result (cons (f (deref it)) result))
      (set! it (next it)))
    (nreverse result)))

(defn filter [f coll]
  (let [result nil
        it (iter coll)]
    (while it
      (let [item (deref it)]
        (if (f item) (set! result (cons item result))))
      (set! it (next it)))
    (nreverse result)))

(defn reduce [f init coll]
  (let [result init
        it (iter coll)]
    (while it
      (set! result (f (deref it) result))
      (set! it (next it)))
    result))

(defn each [f coll]
  (let [it (iter coll)]
    (while it
      (f (deref it))
      (set! it (next it))))
  nil)

(defn some [pred coll]
  (let [result nil
        it (iter coll)]
    (while (and it (not result))
      (let [value (pred (deref it))]
        (if value (set! result value)))
      (set! it (next it)))
    result))

(defn every [pred coll]
  (let [result true
        it (iter coll)]
    (while (and it result)
      (if (not (pred (deref it))) (set! result false))
      (set! it (next it)))
    result))

(defn member? [x coll]
  (let [found false
        it (iter coll)]
    (while (and it (not found))
      (if (= x (deref it))
          (set! found true)
          (set! it (next it))))
    found))

(defn concat [& colls]
  (let [result nil]
    (each (fn [coll] (each (fn [item] (set! result (cons item result))) coll)) colls)
    (nreverse result)))

(defn reverse [coll] (nreverse coll))

(defn -insert [x sorted]
  (if (nil? sorted)
      (list x)
      (if (<= x (car sorted))
          (cons x sorted)
          (cons (car sorted) (-insert x (cdr sorted))))))

(defn sort [coll]
  (let [result nil]
    (each (fn [x] (set! result (-insert x result))) coll)
    result))

(defn keys [m]
  (let [result nil
        it (iter m)]
    (while it
      (let [[k _] (deref it)] (set! result (cons k result)))
      (set! it (next it)))
    (nreverse result)))

(defn vals [m]
  (let [result nil
        it (iter m)]
    (while it
      (let [[_ v] (deref it)] (set! result (cons v result)))
      (set! it (next it)))
    (nreverse result)))

(defn -range [i end step acc]
  (if (if (> step 0) (< i end) (> i end))
      (-range (+ i step) end step (cons i acc))
      (nreverse acc)))

(defn range [& args]
  (let [n (count args)]
    (if (= n 1)
        (-range 0 (car args) 1 nil)
        (if (= n 2)
            (-range (car args) (car (cdr args)) 1 nil)
            (if (= n 3)
                (if (= (car (cdr (cdr args))) 0)
                    (raise 'range "range step cannot be 0")
                    (-range (car args)
                            (car (cdr args))
                            (car (cdr (cdr args)))
                            nil))
                (raise 'range "range expects 1 to 3 arguments"))))))

(defmacro -for [bindings & body]
  (if-match [[pat coll & rest] bindings]
    (let [it (gensym "it")]
      `(let [,it (iter ,coll)]
         (while ,it
           (let [,pat (deref ,it)]
             (-for ,rest ,@body)
             (set! ,it (next ,it))))))
    `(do ,@body)))

(defmacro for [bindings & body]
  `(-for ,bindings ,@body))

; --- record definitions (P10 surface) ---------------------------------

(defmacro defrecord [name fields]
  `(deftype ,name ,fields))

; --- P14 facilities (required and referred so they are available unqualified)

(require 'langsam.multimethod
         :refer '[make-hierarchy derive isa? defmulti defmethod multimethod?
                  add-method prefer-method])
(require 'langsam.schema
         :refer '[validate valid? coerce])
(require 'langsam.ordered-map
         :refer '[OrderedMap ordered-map ordered-map?])
