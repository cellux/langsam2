; OrderedMap: a nominal insertion-ordered map (P14, PLAN.md §5).
;
; The core `Map` is already insertion-ordered (a P8 divergence from
; `PLAN.md` §5's "unspecified iteration order"), so `OrderedMap` is a thin
; record wrapper that interoperates with the core operations (`get`, `put!`,
; `del!`, `contains?`, `len`, `iter`, `keys`, `vals`) through the `Indexable`,
; `Sized`, and `Iterable` protocols. Field access on the record still works
; because a known record field takes precedence over the `Indexable` fallback.

(ns langsam.ordered-map)

(declare OrderedMap ordered-map ordered-map?)

(deftype OrderedMap [map])

(defn ordered-map
  "Create an OrderedMap. With no arguments it is empty; with one map argument
  it copies its entries; otherwise arguments are alternating key/value pairs."
  [& args]
  (cond
    (nil? args)
    (OrderedMap {:map {}})

    (and (= (count args) 1) (map? (car args)))
    (let [entries (car args)
          result {}
          it (iter entries)]
      (while it
        (let [pair (deref it)]
          (put! result (get pair 0) (get pair 1)))
        (set! it (next it)))
      (OrderedMap {:map result}))

    :else
    (let [it (iter args)
          result {}]
      (while it
        (let [k (deref it)]
          (set! it (next it))
          (if it
              (do (put! result k (deref it))
                  (set! it (next it)))
              nil)))
      (OrderedMap {:map result}))))

(defn ordered-map?
  "True when `x` is an OrderedMap."
  [x]
  (type-isa? x OrderedMap))

(extend-type OrderedMap Indexable
  (get [self k] (get (:map self) k))
  (contains [self k] (contains? (:map self) k))
  (put [self k v] (put! (:map self) k v))
  (del [self k] (del! (:map self) k)))

(extend-type OrderedMap Sized
  (len [self] (len (:map self))))

(extend-type OrderedMap Iterable
  (iter [self] (iter (:map self))))

(extend-type OrderedMap Showable
  (repr [self] (repr (:map self)))
  (str [self] (str (:map self))))
