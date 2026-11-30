(do (defrecord Point [x y])
    (let [p (Point {:x 1 :y 2})]
      (list (:x p) (:y p) (record? p) (type-name (type p)))))
