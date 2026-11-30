(do (defn make-adder [x] (fn [y] (+ x y))) ((make-adder 2) 3))
