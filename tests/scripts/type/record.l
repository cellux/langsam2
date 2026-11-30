(deftype Point [x y])

(let [p (Point {:x 1 :y 2})]
  (put! p :x 10)
  (list (get p :x) (get p :y) (len p)))
