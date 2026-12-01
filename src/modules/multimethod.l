; Multimethods and explicit hierarchies (P14, PLAN.md §8).
;
; A hierarchy is a mutable map `{child [parent...]}`. A multimethod is a
; `Multimethod` record whose `invoke` implementation dispatches on the result
; of its dispatch function: the exact value, then ancestors via `isa?`, then
; `:default`, reporting ambiguity unless a preference resolves it. Adding a
; method clears the multimethod's resolve cache.
;
; Methods and cache are lists of `[dispatch-value method]` pairs rather than
; maps, because a dispatch value may be a composite (e.g. a vector) that core
; maps reject as a mutable key.

(ns langsam.multimethod)

(declare make-hierarchy derive isa? -hierarchy-isa?
         make-multimethod multimethod? add-method prefer-method
         -lookup -prefers? -select-candidate -resolve-method)

; --- hierarchies -------------------------------------------------------

(defn make-hierarchy
  "An empty dispatch hierarchy."
  []
  @{})

(defn derive
  "Record that `child` derives from `parent` in hierarchy `h`; returns `h`."
  [h child parent]
  (let [parents (get h child)]
    (if (member? parent parents)
        h
        (do (put! h child (cons parent parents))
            h))))

(defn -hierarchy-isa?
  "True when `child` derives from `parent` in `h` (transitively)."
  [h child parent]
  (if (= child parent)
      true
      (let [parents (get h child)]
        (if (nil? parents)
            false
            (if (some (fn [p] (-hierarchy-isa? h p parent)) parents)
                true
                false)))))

(defn isa?
  "Two arguments: the type check. Three arguments: `x` satisfies `y` under the
  hierarchy `h` (identity, derivation, or type)."
  [& args]
  (let [n (count args)]
    (cond
      (= n 2) (type-isa? (car args) (car (cdr args)))
      (= n 3) (let [h (car args)
                    x (car (cdr args))
                    y (car (cdr (cdr args)))]
                (if (= x y)
                    true
                    (if (-hierarchy-isa? h x y)
                        true
                        (type-isa? x y))))
      :else (raise 'isa? "isa? expects 2 or 3 arguments"))))

; --- multimethods ------------------------------------------------------

(deftype Multimethod [name dispatch hierarchy methods cache prefers])

(defn make-multimethod
  "Create a multimethod named `name` dispatching through `dispatch`."
  [name dispatch &opt hierarchy]
  (Multimethod {:name name
                :dispatch dispatch
                :hierarchy (if (nil? hierarchy) (make-hierarchy) hierarchy)
                :methods nil
                :cache nil
                :prefers nil}))

(defn multimethod?
  "True when `x` is a multimethod."
  [x]
  (type-isa? x Multimethod))

(defn add-method
  "Attach `method` for `dispatch-value`, invalidating the resolve cache."
  [mm dispatch-value method]
  (put! mm :methods (cons [dispatch-value method] (:methods mm)))
  (put! mm :cache nil)
  mm)

(defn prefer-method
  "Prefer `preferred` over `over` when both match; invalidates the cache."
  [mm preferred over]
  (put! mm :prefers (cons [preferred over] (:prefers mm)))
  (put! mm :cache nil)
  mm)

(defn -lookup
  "The method paired with `dispatch-value` in `pairs`, or nil."
  [pairs dispatch-value]
  (some (fn [pair] (if (= (get pair 0) dispatch-value) (get pair 1) nil))
        pairs))

(defn -prefers?
  "True when `a` is explicitly preferred over `b`."
  [mm a b]
  (if (some (fn [pair] (if (and (= (get pair 0) a) (= (get pair 1) b)) true false))
            (:prefers mm))
      true
      false))

(defn -select-candidate
  "Choose among matching dispatch values, or raise on ambiguity."
  [mm candidates]
  (if (nil? (cdr candidates))
      (car candidates)
      (let [chosen (some (fn [a]
                           (if (every (fn [b] (if (= a b) true (-prefers? mm a b)))
                                      candidates)
                               a
                               nil))
                         candidates)]
        (if (nil? chosen)
            (raise 'invoke "ambiguous dispatch: %s" candidates)
            chosen))))

(defn -resolve-method
  "The method for `dispatch-value`: exact, then ancestors, then `:default`."
  [mm dispatch-value]
  (let [cached (-lookup (:cache mm) dispatch-value)]
    (if (nil? cached)
        (let [methods (:methods mm)
              hierarchy (:hierarchy mm)
              exact (-lookup methods dispatch-value)
              method (if (nil? exact)
                         (let [candidates (filter
                                           (fn [pair]
                                             (-hierarchy-isa? hierarchy
                                                              dispatch-value
                                                              (get pair 0)))
                                           methods)]
                           (if (nil? candidates)
                               (-lookup methods :default)
                               (-lookup methods
                                        (-select-candidate
                                         mm
                                         (map (fn [p] (get p 0)) candidates)))))
                         exact)]
          (if (nil? method)
              nil
              (do (put! mm :cache (cons [dispatch-value method] (:cache mm)))
                  method)))
        cached)))

(extend-type Multimethod Invokable
  (invoke [self & args]
    (let [dispatch-value (apply (:dispatch self) args)
          method (-resolve-method self dispatch-value)]
      (if (nil? method)
          (raise 'invoke "no method in %s for dispatch value %s"
                 (:name self) dispatch-value)
          (apply method args)))))

(defmacro defmulti
  "Define `name` as a multimethod dispatching through `dispatch`."
  [name dispatch &opt hierarchy]
  `(def ,name (langsam.multimethod/make-multimethod ',name ,dispatch ,hierarchy)))

(defmacro defmethod
  "Attach an implementation `(defmethod name dispatch-value [args] body)`."
  [name dispatch-value & body]
  `(langsam.multimethod/add-method ,name ,dispatch-value (fn ,@body)))
