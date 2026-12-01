; Schemas: explicit validation and coercion (P14, PLAN.md §6).
;
; A schema is ordinary data:
;   - a type descriptor:                 Int, String, Point, ...
;   - `[:vector S]`:                     every element satisfies S
;   - `[:map [:k S] ...]`:               present fields satisfy S
;   - `[:or S ...]`:                     satisfies at least one
;   - `[:enum v ...]`:                   is one of the listed values
;
; `validate`/`coerce` raise kind `schema` with the failing location and reason.
; Coercion rules: a type descriptor converts through `Type/new`; `:or` tries
; each alternative in order; `:vector`/`:map` coerce their elements/fields;
; `:enum` only validates. Values are not coerced unless a rule applies.

(ns langsam.schema)

(declare validate valid? coerce -validate -coerce -schema-kind -fail)

(defn -schema-kind
  "The leading keyword of a `[:kind ...]` schema, or nil."
  [schema]
  (if (and (or (tuple? schema) (vector? schema)) (> (len schema) 0))
      (get schema 0)
      nil))

(defn -child
  "Extend a location string with a bracketed vector index."
  [where part]
  (if (or (nil? where) (= where "")) part (str where part)))

(defn -field
  "Extend a location string with a map field name."
  [where k]
  (if (or (nil? where) (= where "")) (str k) (str where " " k)))

(defn -fail
  "Raise a `schema` error naming the location, expected shape, and actual type."
  [where expected actual]
  (raise 'schema "%s: expected %s, got %s"
         (if (or (nil? where) (= where "")) "value" (str "at " where))
         expected
         (type-name (type actual))))

(defn -validate
  [schema value where]
  (let [kind (-schema-kind schema)]
    (cond
      (type? schema)
      (if (type-isa? value schema) value (-fail where (type-name schema) value))

      (= kind :or)
      (if (some (fn [alt] (valid? alt value)) (slice schema 1))
          value
          (-fail where (str "one of " (slice schema 1)) value))

      (= kind :enum)
      (if (member? value (slice schema 1))
          value
          (-fail where (str "one of " (slice schema 1)) value))

      (= kind :vector)
      (do (if (not (or (tuple? value) (vector? value))) (-fail where "Tuple" value))
          (each (fn [i]
                  (-validate (get schema 1) (get value i) (-child where (str "[" i "]"))))
                (range (len value)))
          value)

      (= kind :map)
      (do (if (not (or (map? value) (struct? value))) (-fail where "Struct" value))
          (each (fn [field]
                  (let [k (get field 0)
                        s (get field 1)]
                    (if (contains? value k)
                        (-validate s (get value k) (-field where k))
                        nil)))
                (slice schema 1))
          value)

      :else
      (raise 'schema "invalid schema: %s" schema))))

(defn validate
  "Return `value` when it satisfies `schema`, else raise kind `schema`."
  [schema value]
  (-validate schema value ""))

(defn valid?
  "True when `value` satisfies `schema`."
  [schema value]
  (try (do (-validate schema value "") true)
       (catch e false)))

(defn -coerce
  [schema value where]
  (let [kind (-schema-kind schema)]
    (cond
      (type? schema)
      (if (type-isa? value schema)
          value
          (try (schema value)
               (catch e (-fail where (type-name schema) value))))

      (= kind :or)
      (let [alts (slice schema 1)
            result (some (fn [alt] (try (-coerce alt value where) (catch e nil)))
                         alts)]
        (if (nil? result)
            (-fail where (str "one of " alts) value)
            result))

      (= kind :enum)
      (if (member? value (slice schema 1))
          value
          (-fail where (str "one of " (slice schema 1)) value))

      (= kind :vector)
      (do (if (not (or (tuple? value) (vector? value))) (-fail where "Tuple" value))
          (let [result (Vector value)]
            (each (fn [i]
                    (put! result i
                          (-coerce (get schema 1) (get result i)
                                   (-child where (str "[" i "]")))))
                  (range (len result)))
            (if (tuple? value) (Tuple result) result)))

      (= kind :map)
      (do (if (not (or (map? value) (struct? value))) (-fail where "Struct" value))
          (let [result (Map value)]
            (each (fn [field]
                    (let [k (get field 0)
                          s (get field 1)]
                      (if (contains? result k)
                          (put! result k
                                (-coerce s (get result k) (-field where k)))
                          nil)))
                  (slice schema 1))
            (if (struct? value) (Struct result) result)))

      :else
      (raise 'schema "invalid schema: %s" schema))))

(defn coerce
  "Coerce `value` to `schema` (per the documented rules), or raise kind
  `schema`."
  [schema value]
  (-coerce schema value ""))
